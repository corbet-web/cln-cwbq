//! The program: it reads the arguments and the files, calls the library and sets the exit code.
//! 0 passed, 1 failed, 2 could not run, 3 unproven.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cwbq::check::{Options, check, outside};
use cwbq::design::{Answers, Design};
use cwbq::folder::Folder;
use cwbq::judged::{self, Told};
use cwbq::problem::Problem;
use cwbq::report::{Report, State};

const USAGE: &str =
    "cwbq check <folder> [--design <file or ->] [--answers <file>] [--report <file>] [--json]
    [--served <path>]...   a path the host answers itself, so a link to it needs no file
    with --report, judged.json beside it: --place <org/repo> [--type <word or path>]
    [--request-id <id>] [--maker <name>] [--model <name>] [--session <id>] [--previous <sha256:…>]
cwbq look  <folder> --design <file> --out <dir>
cwbq digest <folder>
cwbq --version";

#[derive(Default)]
struct Args {
    command: String,
    folder: PathBuf,
    design: Option<PathBuf>,
    answers: Option<PathBuf>,
    report: Option<PathBuf>,
    out: Option<PathBuf>,
    json: bool,
    served: Vec<String>,
    told: Told,
    /// Whether anything meant for `judged.json` was said.
    said: bool,
}

/// An option of `check` that only `judged.json` uses.
fn about_the_piece(a: &mut Args, option: &str, value: String) -> Result<(), Problem> {
    let slot = match option {
        "--place" => {
            let mut parts = value.split('/');
            let ok = matches!((parts.next(), parts.next(), parts.next()),
                (Some(o), Some(r), None) if !o.is_empty() && !r.is_empty());
            if !ok {
                return Err(usage("--place is <org>/<repo>"));
            }
            a.told.place = value;
            a.said = true;
            return Ok(());
        }
        "--previous" => {
            let hex = value.strip_prefix("sha256:").unwrap_or_default();
            if hex.len() != 64 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                return Err(usage("--previous is sha256: and 64 hex digits"));
            }
            &mut a.told.previous
        }
        "--type" => &mut a.told.kind,
        "--request-id" => &mut a.told.request_id,
        "--maker" => &mut a.told.maker,
        "--model" => &mut a.told.model,
        _ => &mut a.told.session,
    };
    *slot = Some(value);
    a.said = true;
    Ok(())
}

fn usage(why: &str) -> Problem {
    Problem::new(
        "usage",
        "The command was not understood",
        format!("{why}\n{USAGE}"),
    )
}

fn arguments(mut words: impl Iterator<Item = std::ffi::OsString>) -> Result<Args, Problem> {
    let mut a = Args {
        command: words
            .next()
            .and_then(|c| c.into_string().ok())
            .ok_or_else(|| usage("no command"))?,
        ..Args::default()
    };
    let mut folder = None;
    while let Some(word) = words.next() {
        let text = word.to_str().unwrap_or_default().to_owned();
        let mut value = || {
            words
                .next()
                .map(PathBuf::from)
                .ok_or_else(|| usage(&format!("{text} needs a value")))
        };
        match (a.command.as_str(), text.as_str()) {
            ("check" | "look", "--design") => a.design = Some(value()?),
            ("check", "--answers") => a.answers = Some(value()?),
            ("check", "--report") => a.report = Some(value()?),
            ("check", "--json") => a.json = true,
            ("check", "--served") => {
                // Without the leading slash it would match no link, and nobody would notice.
                let path = value()?
                    .into_os_string()
                    .into_string()
                    .ok()
                    .filter(|p| p.starts_with('/'))
                    .ok_or_else(|| usage("--served is a path beginning with /"))?;
                a.served.push(path);
            }
            (
                "check",
                "--place" | "--type" | "--request-id" | "--maker" | "--model" | "--session"
                | "--previous",
            ) => {
                let value = value()?
                    .into_os_string()
                    .into_string()
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| usage(&format!("{text} needs a value")))?;
                about_the_piece(&mut a, &text, value)?;
            }
            ("look", "--out") => a.out = Some(value()?),
            _ if text.starts_with("--") => return Err(usage(&format!("unknown option {text}"))),
            _ if folder.is_none() => folder = Some(PathBuf::from(word)),
            _ => return Err(usage("more than one folder")),
        }
    }
    a.folder = folder.ok_or_else(|| usage("no folder"))?;
    Ok(a)
}

fn read(path: &Path) -> Result<String, Problem> {
    let fail = |e: std::io::Error| {
        Problem::new(
            "read",
            "A file could not be read",
            format!("{}: {e}", path.display()),
        )
    };
    if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map_err(fail)?;
        return Ok(text);
    }
    std::fs::read_to_string(path).map_err(fail)
}

fn write(path: &Path, text: &str) -> Result<(), Problem> {
    std::fs::write(path, text).map_err(|e| {
        Problem::new(
            "write",
            "A file could not be written",
            format!("{}: {e}", path.display()),
        )
    })
}

fn json<T: serde::Serialize>(value: &T) -> Result<String, Problem> {
    serde_json::to_string_pretty(value)
        .map_err(|e| Problem::new("write", "The report could not be written", e.to_string()))
}

/// The line as text, or why there is none: it has to meet `caie`'s rules, and name the commit
/// of this program.
fn judged_line(report: &Report, design: Option<&Design>, told: &Told) -> Result<String, String> {
    let commit = judged::BUILT_FROM.ok_or("this build of cwbq does not know its commit")?;
    let line = judged::judged(report, design, told, commit).map_err(|e| format!("{e:#}"))?;
    serde_json::to_string(&line).map_err(|e| e.to_string())
}

fn run() -> Result<u8, Problem> {
    let mut words = std::env::args_os().skip(1).peekable();
    if words.peek().is_some_and(|w| w == "--version") {
        let commit = judged::BUILT_FROM.unwrap_or("commit unknown");
        println!("cwbq {} ({commit})", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    let a = arguments(words)?;
    match a.command.as_str() {
        "digest" => {
            println!("{}", Folder::read(&a.folder)?.digest());
            Ok(0)
        }
        "check" => {
            let design = a.design.as_deref().map(read).transpose()?;
            let design = design.as_deref().map(Design::parse).transpose()?;
            let answers = a.answers.as_deref().map(read).transpose()?;
            let answers = answers.as_deref().map(Answers::parse).transpose()?;
            // Beside the report, and only when the caller says where the piece is from.
            let line = a
                .report
                .as_ref()
                .filter(|_| !a.told.place.is_empty())
                .map(|r| r.with_file_name(judged::FILE));
            if line.is_some() && line == a.report {
                return Err(usage("the report cannot be called judged.json"));
            }
            for path in [&a.report, &a.answers, &line].into_iter().flatten() {
                outside(&a.folder, path)?;
            }
            let options = Options {
                served: a.served,
                ..Options::from_env()
            };
            let report = check(&a.folder, design.as_ref(), answers.as_ref(), &options)?;
            if let Some(path) = &a.report {
                write(path, &(json(&report)? + "\n"))?;
            }
            let why = match &line {
                Some(path) => match judged_line(&report, design.as_ref(), &a.told) {
                    Ok(text) => {
                        write(path, &(text + "\n"))?;
                        None
                    }
                    Err(why) => Some(why),
                },
                None if a.report.is_none() && !a.said => None,
                None if a.told.place.is_empty() => Some("--place was not given".to_owned()),
                None => Some("there is no --report to put it beside".to_owned()),
            };
            // The verdict stands either way.
            if let Some(why) = why {
                eprintln!("No judged.json was written: {why}.");
            }
            if a.json {
                println!("{}", json(&report)?);
            } else {
                print!("{}", report.text());
            }
            Ok(match report.verdict {
                State::Passed => 0,
                State::Failed => 1,
                State::Unproven | State::Unmeasured => 3,
            })
        }
        "look" => {
            let design = a
                .design
                .as_deref()
                .ok_or_else(|| usage("--design is needed"))?;
            let design = Design::parse(&read(design)?)?;
            let out = a.out.ok_or_else(|| usage("--out is needed"))?;
            let questions = cwbq::look::look(&a.folder, &design, &out, &Options::from_env())?;
            println!(
                "{} questions and the pictures are in {}",
                questions.questions.len(),
                out.display()
            );
            Ok(0)
        }
        other => Err(usage(&format!("unknown command {other}"))),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(problem) => {
            eprintln!(
                "{}",
                serde_json::to_string(&problem).unwrap_or_else(|_| problem.to_string())
            );
            ExitCode::from(2)
        }
    }
}
