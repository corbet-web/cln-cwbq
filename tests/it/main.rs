//! Every fault rule and every measure with a page that breaks it and one that keeps it.
//!
//! The browser tests need Chromium (`CWBQ_CHROMIUM` or `chromium` on PATH) and axe-core
//! (`CWBQ_AXE`, or `target/axe/axe.min.js`). A missing one fails the tests. No page here reaches
//! another host. The two scanners are stand-ins with the arguments and exit codes of the real
//! ones (`corpus/tools`).

mod cli;
mod eyes;
mod judged;
mod measures;
mod rendered;
mod static_rules;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cwbq::browser::Launch;
use cwbq::check::Options;
use cwbq::gather::Gather;
use cwbq::report::{Check, State};
use cwbq::scanners::Scanners;

pub fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn corpus() -> PathBuf {
    manifest().join("tests/corpus")
}

pub fn chromium() -> PathBuf {
    let found = std::env::var_os("CWBQ_CHROMIUM")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|d| d.join("chromium"))
                .find(|p| p.is_file())
        });
    found.expect("these tests need Chromium: put `chromium` on PATH or set CWBQ_CHROMIUM")
}

pub fn axe() -> PathBuf {
    let path = std::env::var_os("CWBQ_AXE")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest().join("target/axe/axe.min.js"));
    assert!(
        path.is_file(),
        "these tests need axe-core: set CWBQ_AXE to its axe.min.js ({})",
        path.display()
    );
    path
}

pub fn scanners() -> Scanners {
    Scanners {
        leak_scan: Some(corpus().join("tools/leak-scan")),
        patterns: Some(corpus().join("tools/leak-patterns.txt")),
        gitleaks: Some(corpus().join("tools/gitleaks")),
    }
}

/// One phone screen in light, unless a test asks for more.
pub fn options() -> Options {
    Options {
        gather: Gather {
            launch: Launch {
                chromium: chromium(),
                offline: true,
                no_sandbox: std::env::var_os("CWBQ_NO_SANDBOX").is_some(),
            },
            axe: Some(axe()),
            step: Duration::from_secs(60),
            settle: Duration::from_millis(100),
        },
        scanners: scanners(),
        widths: vec![360],
        schemes: vec![false],
        served: Vec::new(),
    }
}

/// A temporary folder, removed when the test ends.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cwbq-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let temp = Self(dir);
        for (name, text) in files {
            temp.write(name, text);
        }
        temp
    }

    pub fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(path, bytes).expect("write");
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A page that keeps every fault rule; `head` and `body` add to it.
pub fn page(head: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Fixture</title>\
<style>body{{font:16px/1.5 sans-serif;margin:0;padding:1rem;background:#fff;color:#111}}</style>{head}</head>\
<body><main><h1>Fixture</h1><p>Plain text that fits and reads well.</p>{body}</main></body></html>"
    )
}

/// The failed entries of a rule, those of one page when it is named.
pub fn failed<'a>(checks: &'a [Check], id: &str, page: &str) -> Vec<&'a Check> {
    checks
        .iter()
        .filter(|c| c.id == id && c.state == State::Failed && c.page.as_deref() == Some(page))
        .collect()
}
