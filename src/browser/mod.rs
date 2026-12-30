//! Chromium, driven by the DevTools protocol over `--remote-debugging-pipe`: no open port that
//! another process on this shared machine could connect to.
//!
//! The browser is started in its own process group with its own profile folder. Dropping
//! [`Chromium`] ends the group and whatever still names that profile, then removes the folder, so
//! a hanging page leaves nothing behind.

pub mod load;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Chromium reads the protocol on descriptor 3 and writes it on 4. The standard library cannot
/// hand a child those numbers without `unsafe`, so a shell moves the two pipes there.
///
/// The shell stays and removes the profile when the browser has ended. That is what tidies up when
/// this program is itself killed: the pipe closes, Chromium ends, the shell is still there.
const TO_PIPE: &str =
    r#""$0" "$@" 3<&0 4>&1 </dev/null >/dev/null; rm -rf -- "$CWBQ_PROFILE" 2>/dev/null"#;

const FLAGS: &[&str] = &[
    "--headless=new",
    "--remote-debugging-pipe",
    // Never the graphics card: WebGL is drawn in software.
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--disable-gpu",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-extensions",
    "--disable-dev-shm-usage",
    "--hide-scrollbars",
    "--mute-audio",
    // The browser's own errands would send requests nobody asked for.
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-sync",
    "--disable-breakpad",
    "--disable-crash-reporter",
    // Frames from other sites stay in the page's process, so their requests are seen.
    "--disable-site-isolation-trials",
    "--disable-features=IsolateOrigins,site-per-process,Translate,OptimizationHints,MediaRouter",
];

/// How to start a browser.
#[derive(Debug, Clone)]
pub struct Launch {
    pub chromium: PathBuf,
    /// Foreign hosts resolve to nothing: the check sends nothing outside this machine.
    pub offline: bool,
    /// For containers where Chromium's sandbox cannot start.
    pub no_sandbox: bool,
}

pub struct Chromium {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    next: u64,
    pub(crate) events: Vec<Value>,
    profile: PathBuf,
}

static PROFILES: AtomicU64 = AtomicU64::new(0);

/// Chromium puts a Unix socket below its temporary folder, and such an address may hold 107
/// bytes. With a deeper TMPDIR than this the browser would not start at all.
const LONGEST_BASE: usize = 32;

fn new_profile() -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let mut base = std::env::temp_dir();
    if base.as_os_str().len() > LONGEST_BASE {
        base = "/tmp".into();
    }
    let dir = base.join(format!(
        "cwbq-{}-{}-{stamp}",
        std::process::id(),
        PROFILES.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

impl Chromium {
    pub fn start(how: &Launch, deadline: Instant) -> Result<Self, String> {
        let profile = new_profile().map_err(|e| format!("no profile folder: {e}"))?;
        // Kept open here, so that it can still be read after the folder is gone.
        let mut log = std::fs::File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(profile.join("stderr.log"))
            .map_err(|e| e.to_string())?;
        let errors = log.try_clone().map_err(|e| e.to_string())?;
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(TO_PIPE)
            .arg(&how.chromium)
            .args(FLAGS)
            .arg(format!("--user-data-dir={}", profile.display()))
            // Whatever the browser leaves lying about goes into the folder that is removed.
            .env("TMPDIR", &profile)
            .env("CWBQ_PROFILE", &profile)
            // The user's own browser flags and settings have no say in a check.
            .env("XDG_CONFIG_HOME", profile.join("config"))
            .env("XDG_CACHE_HOME", profile.join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .process_group(0);
        if how.offline {
            command.arg("--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1");
        }
        if how.no_sandbox {
            command.arg("--no-sandbox");
        }
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&profile);
                return Err(format!("{}: {e}", how.chromium.display()));
            }
        };
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            end(&mut child, &profile);
            return Err("no pipe to the browser".into());
        };
        let (send, messages) = channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            let mut buffer = Vec::new();
            // Messages are JSON texts, each ended by a zero byte.
            while matches!(output.read_until(0, &mut buffer), Ok(n) if n > 0) {
                if buffer.last() == Some(&0) {
                    buffer.pop();
                }
                if let Ok(message) = serde_json::from_slice::<Value>(&buffer)
                    && send.send(message).is_err()
                {
                    break;
                }
                buffer.clear();
            }
        });
        let mut browser = Self {
            child,
            input,
            messages,
            next: 0,
            events: Vec::new(),
            profile,
        };
        match browser.call(None, "Browser.getVersion", json!({}), deadline) {
            Ok(_) => Ok(browser),
            Err(e) => {
                let mut said = String::new();
                let _ = log
                    .seek(SeekFrom::Start(0))
                    .and_then(|_| log.read_to_string(&mut said));
                let tail: Vec<&str> = said.lines().rev().take(3).collect();
                Err(format!(
                    "{} did not answer: {e}; it said: {}",
                    how.chromium.display(),
                    tail.join(" | ")
                ))
            }
        }
    }

    /// The process group of the browser and the folder of its profile.
    pub fn footprint(&self) -> (u32, &Path) {
        (self.child.id(), &self.profile)
    }

    fn send(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<u64, String> {
        self.next += 1;
        let mut message = json!({ "id": self.next, "method": method, "params": params });
        if let Some(s) = session {
            message["sessionId"] = json!(s);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        self.input
            .write_all(&bytes)
            .map_err(|e| format!("the browser is gone: {e}"))?;
        Ok(self.next)
    }

    /// The next message before the deadline. Events are kept; a dialog is closed at once, since
    /// an open `alert` stops the page for good.
    fn receive(&mut self, deadline: Instant, what: &str) -> Result<Value, String> {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = match self.messages.recv_timeout(left) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!("the time limit passed while waiting for {what}"));
            }
            Err(RecvTimeoutError::Disconnected) => return Err("the browser ended".into()),
        };
        if message["method"] == "Page.javascriptDialogOpening" {
            let session = message["sessionId"].as_str().map(str::to_owned);
            self.send(
                session.as_deref(),
                "Page.handleJavaScriptDialog",
                json!({ "accept": false }),
            )?;
        }
        Ok(message)
    }

    pub(crate) fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        deadline: Instant,
    ) -> Result<Value, String> {
        let id = self.send(session, method, params)?;
        loop {
            let message = self.receive(deadline, method)?;
            if message["id"].as_u64() == Some(id) {
                return match message.get("error") {
                    Some(e) => Err(format!("{method}: {}", e["message"])),
                    None => Ok(message["result"].clone()),
                };
            }
            if message.get("method").is_some() {
                self.events.push(message);
            }
        }
    }

    pub(crate) fn wait_for(
        &mut self,
        session: &str,
        method: &str,
        deadline: Instant,
    ) -> Result<(), String> {
        let is = |m: &Value| m["method"] == method && m["sessionId"] == session;
        if self.events.iter().any(is) {
            return Ok(());
        }
        loop {
            let message = self.receive(deadline, method)?;
            if message.get("method").is_some() {
                let found = is(&message);
                self.events.push(message);
                if found {
                    return Ok(());
                }
            }
        }
    }

    /// Lets the page run for a while and keeps what it says.
    pub(crate) fn pump(&mut self, how_long: Duration) -> Result<(), String> {
        let until = Instant::now() + how_long;
        while Instant::now() < until {
            match self.receive(until, "the page to settle") {
                Ok(message) if message.get("method").is_some() => self.events.push(message),
                Ok(_) => {}
                Err(e) if e.starts_with("the time limit") => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// Ends the browser with its children and removes the profile.
fn end(child: &mut Child, profile: &Path) {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};
    if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(group, Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    // A helper that left the group still carries the profile's path in its command line. The
    // path is unique to this run, so nothing of anybody else can match.
    let needle = profile.as_os_str().as_encoded_bytes();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<i32>().ok())
        else {
            continue;
        };
        let named = std::fs::read(entry.path().join("cmdline"))
            .is_ok_and(|c| c.windows(needle.len()).any(|w| w == needle));
        if named && let Some(pid) = Pid::from_raw(pid) {
            let _ = kill_process(pid, Signal::KILL);
        }
    }
    // A process just killed may still write its last file while the folder is being removed.
    for _ in 0..20 {
        if std::fs::remove_dir_all(profile).is_ok() || !profile.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Drop for Chromium {
    fn drop(&mut self) {
        // Asked first, so that it can tidy up; a browser that does not answer is ended anyway.
        if self.send(None, "Browser.close", json!({})).is_ok() {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
                // Its last messages are read, or it could wait for room in the pipe.
                let _ = self.messages.recv_timeout(Duration::from_millis(20));
            }
        }
        let profile = self.profile.clone();
        end(&mut self.child, &profile);
    }
}
