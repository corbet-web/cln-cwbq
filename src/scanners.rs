//! The two scanners over the folder on disk: `leak-scan` for private strings (with its
//! private patterns file) and `gitleaks` for secrets. A scanner that is not there, fails or
//! takes too long leaves its rule unproven: nobody looked.

use regex::Regex;
use serde_json::Value;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::folder::Folder;
use crate::report::{Check, State};

#[derive(Debug, Clone, Default)]
pub struct Scanners {
    /// `leak-scan` (CWBQ_LEAKSCAN).
    pub leak_scan: Option<PathBuf>,
    /// Its patterns (CWBQ_LEAK_PATTERNS).
    pub patterns: Option<PathBuf>,
    /// `gitleaks`.
    pub gitleaks: Option<PathBuf>,
}

/// Files by which a folder would tell a scanner what to overlook. A finished web folder has no
/// business bringing them, and they would be published with it.
const LEAK_SETTINGS: [&str; 1] = [".leak-allow"];
const SECRET_SETTINGS: [&str; 2] = [".gitleaks.toml", ".gitleaksignore"];

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// A temporary folder of our own, removed when done.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cwbq-scan-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs a tool with a time limit. Output goes to files, so a talkative tool cannot block.
fn run(mut command: Command, scratch: &Path, limit: Duration) -> Result<Ran, String> {
    let file = |name: &str| std::fs::File::create(scratch.join(name)).map_err(|e| e.to_string());
    let mut child = command
        .stdin(Stdio::null())
        .stdout(file("out")?)
        .stderr(file("err")?)
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let read = |n: &str| {
                std::fs::read(scratch.join(n))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default()
            };
            return Ok(Ran {
                code: status.code(),
                stdout: read("out"),
                stderr: read("err"),
            });
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it did not end within {}s", limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `leak-scan` is a Python script, often without the right to be executed; run it isolated.
fn leak_command(tool: &Path) -> Command {
    let python = std::fs::read(tool).is_ok_and(|b| {
        let first = b.split(|c| *c == b'\n').next().unwrap_or_default();
        first.starts_with(b"#!") && String::from_utf8_lossy(first).contains("python")
    });
    if python || tool.extension().is_some_and(|e| e == "py") {
        let mut c = Command::new("python3");
        c.arg("-I").arg(tool);
        c
    } else {
        Command::new(tool)
    }
}

fn settings_of<'a>(folder: &'a Folder, names: &[&str]) -> Vec<&'a str> {
    folder
        .paths()
        .filter(|p| names.contains(&p.rsplit('/').next().unwrap_or_default()))
        .collect()
}

fn brought(id: &str, files: &[&str]) -> Vec<Check> {
    files
        .iter()
        .map(|f| {
            let mut c = Check::failed(
                id,
                "the folder brings settings that tell the scanner what to overlook",
            );
            c.place = Some((*f).to_owned());
            c
        })
        .collect()
}

fn shorten(s: &str) -> String {
    s.chars().take(200).collect()
}

/// `path:line: kind` of a leak-scan line. The rest is the text of the file with only the private
/// strings masked, so it may hold a secret, and the report must not repeat one.
fn where_found(line: &str) -> Option<String> {
    let parts = Regex::new(r"^(.*?:\d+: [a-z][a-z0-9-]*)(:|$)").ok()?;
    Some(parts.captures(line)?.get(1)?.as_str().to_owned())
}

/// One entry for each line leak-scan printed: where it found something, `None` when the line
/// cannot be read as that.
fn places(folder: &Folder, stdout: &str) -> Vec<Option<String>> {
    let root = format!("{}/", folder.root().display());
    stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| where_found(&l.replace(&root, "")))
        .collect()
}

fn scan(
    folder: &Folder,
    tool: &Path,
    patterns: &Path,
    scratch: &Path,
    limit: Duration,
) -> Result<Ran, String> {
    let mut c = leak_command(tool);
    c.arg("--patterns").arg(patterns).arg(folder.root());
    run(c, scratch, limit)
}

/// The patterns file without its `@allow-line` entries, every other line byte for byte; `None`
/// when it has none. A line and its directive are what `leak-scan` takes them to be: it reads the
/// file as text, so a lone CR ends a line too, and the directive is the first word.
fn without_allowances(patterns: &[u8]) -> Option<Vec<u8>> {
    let mut kept = Vec::with_capacity(patterns.len());
    let mut any = false;
    let mut rest = patterns;
    while !rest.is_empty() {
        let end = rest
            .iter()
            .position(|b| matches!(b, b'\n' | b'\r'))
            .map_or(rest.len(), |at| {
                at + if rest[at..].starts_with(b"\r\n") {
                    2
                } else {
                    1
                }
            });
        let (line, after) = rest.split_at(end);
        if String::from_utf8_lossy(line).split_whitespace().next() == Some("@allow-line") {
            any = true;
        } else {
            kept.extend_from_slice(line);
        }
        rest = after;
    }
    any.then_some(kept)
}

/// What the `@allow-line` entries let through: what a second run without them finds beyond
/// `found`. The rules stay leak-scan's own, none is repeated here.
fn let_through(
    folder: &Folder,
    tool: &Path,
    patterns: &Path,
    found: &[Option<String>],
    limit: Duration,
) -> Result<Vec<String>, String> {
    let text = std::fs::read(patterns).map_err(|e| e.to_string())?;
    let Some(strict) = without_allowances(&text) else {
        return Ok(Vec::new());
    };
    let scratch = Scratch::new().map_err(|e| e.to_string())?;
    let copy = scratch.0.join("patterns");
    // The patterns are private: for our eyes only, and gone with the folder.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&copy)
        .and_then(|mut f| f.write_all(&strict))
        .map_err(|e| e.to_string())?;
    let ran = scan(folder, tool, &copy, &scratch.0, limit)?;
    let all = match ran.code {
        Some(0) => Vec::new(),
        Some(1) => {
            let all: Option<Vec<String>> = places(folder, &ran.stdout).into_iter().collect();
            all.filter(|a| !a.is_empty())
                .ok_or("what it printed cannot be read")?
        }
        code => return Err(format!("exit {code:?}: {}", shorten(ran.stderr.trim()))),
    };
    // Each finding of the first run stands for one of the second, so that of two alike on one
    // line, one let through is still told.
    let mut known: Vec<&str> = found.iter().flatten().map(String::as_str).collect();
    Ok(all
        .into_iter()
        .filter(|place| match known.iter().position(|k| k == place) {
            Some(at) => {
                known.swap_remove(at);
                false
            }
            None => true,
        })
        .collect())
}

/// The checks of `cwbq.leak`, and what the patterns file let through.
fn leaks(folder: &Folder, s: &Scanners, limit: Duration) -> (Vec<Check>, Vec<String>) {
    const ID: &str = "cwbq.leak";
    let open = |why: String| Check::untooled(ID, "leak-scan", why);
    let own = settings_of(folder, &LEAK_SETTINGS);
    if !own.is_empty() {
        return (brought(ID, &own), Vec::new());
    }
    let (Some(tool), Some(patterns)) = (&s.leak_scan, &s.patterns) else {
        let why = "leak-scan is not configured: CWBQ_LEAKSCAN names the program, CWBQ_LEAK_PATTERNS its patterns";
        return (vec![open(why.into())], Vec::new());
    };
    for (what, path) in [("leak-scan", tool), ("the patterns file", patterns)] {
        if !path.is_file() {
            let why = format!("{what} is not there: {}", path.display());
            return (vec![open(why)], Vec::new());
        }
    }
    let ran = Scratch::new()
        .map_err(|e| e.to_string())
        .and_then(|scratch| scan(folder, tool, patterns, &scratch.0, limit));
    let (mut checks, found) = match ran {
        Ok(r) if r.code == Some(0) => (vec![Check::passed(ID)], Vec::new()),
        Ok(r) if r.code == Some(1) => {
            let found = places(folder, &r.stdout);
            let mut checks: Vec<Check> = found
                .iter()
                .map(|place| {
                    let mut c = Check::failed(ID, "a private string is in the folder");
                    c.place = place.as_deref().map(shorten);
                    c
                })
                .collect();
            if checks.is_empty() {
                checks.push(Check::failed(ID, "leak-scan found a private string"));
            }
            (checks, found)
        }
        Ok(r) => {
            let why = format!(
                "leak-scan failed with exit {:?}: {}",
                r.code,
                shorten(r.stderr.trim())
            );
            return (vec![open(why)], Vec::new());
        }
        Err(e) => {
            let why = format!("leak-scan could not run: {e}");
            return (vec![open(why)], Vec::new());
        }
    };
    match let_through(folder, tool, patterns, &found, limit) {
        Ok(allowed) => (checks, allowed),
        Err(why) => {
            // An allowance nobody can name must not go through silently.
            checks.retain(|c| c.state != State::Passed);
            checks.push(open(format!(
                "what the patterns file allows cannot be named: {why}"
            )));
            (checks, Vec::new())
        }
    }
}

fn secrets(folder: &Folder, s: &Scanners, limit: Duration) -> Vec<Check> {
    const ID: &str = "cwbq.secret";
    let own = settings_of(folder, &SECRET_SETTINGS);
    if !own.is_empty() {
        return brought(ID, &own);
    }
    let Some(tool) = &s.gitleaks else {
        return vec![Check::untooled(ID, "gitleaks", "gitleaks is not installed")];
    };
    let ran = Scratch::new()
        .map_err(|e| e.to_string())
        .and_then(|scratch| {
            let found = scratch.0.join("found.json");
            let mut c = Command::new(tool);
            c.args([
                "dir",
                "--no-banner",
                "--redact",
                "--ignore-gitleaks-allow",
                "--exit-code",
                "1",
                "--log-level",
                "error",
                "--report-format",
                "json",
                "--report-path",
            ])
            .arg(&found)
            .arg(folder.root());
            let r = run(c, &scratch.0, limit)?;
            // Only file, line and rule are taken from the report, never the value.
            let list: Vec<Value> = std::fs::read(&found)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            Ok((r, list))
        });
    match ran {
        Ok((r, _)) if r.code == Some(0) => vec![Check::passed(ID)],
        Ok((r, list)) if r.code == Some(1) => {
            let root = format!("{}/", folder.root().display());
            let found: Vec<Check> = list
                .iter()
                .map(|f| {
                    let mut c = Check::failed(ID, "a secret is in the folder");
                    c.place = Some(format!(
                        "{}:{}",
                        f["File"].as_str().unwrap_or("?").replace(&root, ""),
                        f["StartLine"].as_u64().unwrap_or(0)
                    ));
                    c.seen = f["RuleID"].as_str().map(Value::from);
                    c
                })
                .collect();
            if found.is_empty() {
                vec![Check::failed(ID, "gitleaks found a secret")]
            } else {
                found
            }
        }
        Ok((r, _)) => vec![Check::untooled(
            ID,
            "gitleaks",
            format!(
                "gitleaks failed with exit {:?}: {}",
                r.code,
                shorten(r.stderr.trim())
            ),
        )],
        Err(e) => vec![Check::untooled(
            ID,
            "gitleaks",
            format!("gitleaks could not run: {e}"),
        )],
    }
}

/// Both scanners' checks, and what the patterns file let through, as `path:line: kind`.
pub fn check(folder: &Folder, scanners: &Scanners, limit: Duration) -> (Vec<Check>, Vec<String>) {
    let (mut out, allowed) = leaks(folder, scanners, limit);
    out.extend(secrets(folder, scanners, limit));
    (out, allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_allow_lines_leave_the_patterns_file() {
        let text = b"# @allow-line is told of here\nhost a\n@allow-line host x\r\n  @allow-line host y\rmail b\r\n\n@allow-lines z\n@allow-line host w";
        assert_eq!(
            without_allowances(text).as_deref(),
            Some(&b"# @allow-line is told of here\nhost a\nmail b\r\n\n@allow-lines z\n"[..])
        );
        assert_eq!(without_allowances(b"host a\n# @allow-line host x\n"), None);
    }
}
