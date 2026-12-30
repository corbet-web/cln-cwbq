//! Tells the program which commit it was built from, for `judged.json`: `CWBQ_COMMIT` when the
//! build sets it, else HEAD of this checkout when nothing in it is changed. Otherwise nothing,
//! because a commit would then name a program that is not this one, and no line is written.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Only our own checkout counts, never a repository that happens to lie around the sources.
fn head() -> Option<String> {
    let here = std::env::var("CARGO_MANIFEST_DIR").ok()?;
    let top = git(&["rev-parse", "--show-toplevel"])?;
    if Path::new(&top).canonicalize().ok()? != Path::new(&here).canonicalize().ok()? {
        return None;
    }
    git(&["status", "--porcelain"])?.is_empty().then_some(())?;
    git(&["rev-parse", "HEAD"])
}

fn main() {
    println!("cargo:rerun-if-env-changed=CWBQ_COMMIT");
    for path in ["build.rs", "Cargo.toml", "Cargo.lock", "src"] {
        println!("cargo:rerun-if-changed={path}");
    }
    // A commit changes no source, so git's own files are watched; `logs/HEAD` grows with each one.
    // `--git-path` finds them in a worktree too. One that is missing makes every build ask again,
    // which is right for a checkout before its first commit.
    for name in ["HEAD", "index", "logs/HEAD"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    // A full commit id or nothing: `judged.json` takes no other name for the program.
    let commit = std::env::var("CWBQ_COMMIT")
        .ok()
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty())
        .or_else(head)
        .filter(|c| {
            matches!(c.len(), 40 | 64) && c.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        });
    if let Some(commit) = commit {
        println!("cargo:rustc-env=CWBQ_BUILT_FROM={commit}");
    }
}
