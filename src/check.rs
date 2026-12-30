//! The check of one folder: faults first, then the design it was built by, then the verdict.

use caie::Judge;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::design::{Answers, Design, DesignCheck, Reply};
use crate::folder::{DIGEST_IS, Folder};
use crate::gather::{Gather, PageSeen, view};
use crate::html;
use crate::measures::{self, Found, Looked, Measured};
use crate::problem::Problem;
use crate::report::{CONTRACT, Check, FolderInfo, Report, State, Tool, Who, verdict};
use crate::scanners::{self, Scanners};
use crate::server::Server;
use crate::{browser::Launch, faults, rendered};

#[derive(Debug, Clone)]
pub struct Options {
    pub gather: Gather,
    pub scanners: Scanners,
    /// The widths the fault rules are asked at, each with every scheme.
    pub widths: Vec<u32>,
    /// `false` light, `true` dark.
    pub schemes: Vec<bool>,
    /// Paths the host answers itself, without a file: a link to exactly one of them is kept.
    pub served: Vec<String>,
}

fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

impl Options {
    /// The tools as the environment names them.
    pub fn from_env() -> Self {
        let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty());
        let file = |n: &str| var(n).map(PathBuf::from);
        let on = |n: &str| var(n).is_some_and(|v| v != "0");
        let seconds = std::env::var("CWBQ_STEP_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|s| *s > 0)
            .unwrap_or(30);
        Self {
            gather: Gather {
                launch: Launch {
                    chromium: file("CWBQ_CHROMIUM")
                        .or_else(|| on_path("chromium"))
                        .unwrap_or_else(|| "chromium".into()),
                    offline: on("CWBQ_OFFLINE"),
                    no_sandbox: on("CWBQ_NO_SANDBOX"),
                },
                axe: file("CWBQ_AXE"),
                step: std::time::Duration::from_secs(seconds),
                settle: std::time::Duration::from_millis(300),
            },
            scanners: Scanners {
                leak_scan: file("CWBQ_LEAKSCAN"),
                patterns: file("CWBQ_LEAK_PATTERNS"),
                gitleaks: on_path("gitleaks"),
            },
            widths: vec![360, 768, 1280],
            schemes: vec![false, true],
            served: Vec::new(),
        }
    }
}

/// Refuses a path inside the checked folder: writing there would change what was checked.
pub fn outside(folder: &Path, path: &Path) -> Result<(), Problem> {
    let fail = |detail: String| Problem::new("place", "That path cannot be used", detail);
    let root = folder
        .canonicalize()
        .map_err(|e| fail(format!("{}: {e}", folder.display())))?;
    let full = std::path::absolute(path).map_err(|e| fail(e.to_string()))?;
    // The nearest part that exists shows where the rest would be made.
    let mut rest = Vec::new();
    let mut at = full.as_path();
    let real = loop {
        match at.canonicalize() {
            Ok(real) => break rest.iter().rev().fold(real, |p, n| p.join(n)),
            Err(_) => match (at.parent(), at.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_owned());
                    at = parent;
                }
                _ => break full.clone(),
            },
        }
    };
    if real.starts_with(&root) {
        return Err(fail(format!(
            "{} lies in the checked folder",
            path.display()
        )));
    }
    Ok(())
}

/// The pages a design is about; the page for a missing address is not one of them.
pub(crate) fn designed(pages: &[PageSeen]) -> Vec<&PageSeen> {
    pages.iter().filter(|p| p.page != "404.html").collect()
}

/// What the probe is told about the design.
fn probe_options(design: Option<&Design>) -> Value {
    let Some(design) = design else {
        return json!({});
    };
    let colours: serde_json::Map<String, Value> = design
        .checks
        .iter()
        .filter(|c| c.measure == "colour.srgb")
        .filter_map(|c| Some((c.id.clone(), c.value.clone()?)))
        .collect();
    json!({ "colours": colours, "flow": design.value_of("web", "section-flow") })
}

fn note_of(check: &DesignCheck, measured: Option<&str>, failed: bool) -> Option<String> {
    let mut parts = Vec::new();
    if failed && !check.kept.is_empty() {
        parts.push(format!("Kept when: {}", check.kept));
    }
    parts.extend(measured.map(str::to_owned));
    if failed && !check.reason.is_empty() {
        parts.push(format!("cdsq reason: {}", check.reason));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// What a pass says when some pages, or all, held nothing to measure, so that nobody takes it for
/// a measurement.
fn nothing_note(found: &[Found]) -> Option<String> {
    let mut what: Vec<&str> = Vec::new();
    for w in found.iter().filter_map(|f| f.nothing) {
        if !what.contains(&w) {
            what.push(w);
        }
    }
    if what.is_empty() {
        return None;
    }
    let mut pages: Vec<&str> = Vec::new();
    for p in found.iter().filter(|f| f.nothing.is_some()) {
        let page = p.page.as_deref().unwrap_or("the site");
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    let what = what.join(", no ");
    Some(if found.iter().any(|f| f.nothing.is_none()) {
        format!("no {what} on {}.", pages.join(", "))
    } else if pages.len() == 1 {
        format!("nothing to measure: no {what} on this page.")
    } else {
        format!("nothing to measure: no {what} on any page.")
    })
}

fn blank(check: &DesignCheck, state: State) -> Check {
    let mut c = Check::new(check.id.clone(), state);
    c.who = check.who;
    c.wanted = check.wanted();
    c
}

/// The pages' answers as entries: every failure, else every reason it stayed open, else one pass.
fn entries(check: &DesignCheck, measured: Measured) -> Vec<Check> {
    let worst = [State::Failed, State::Unproven, State::Unmeasured]
        .into_iter()
        .find(|s| measured.found.iter().any(|f| f.state == *s));
    let Some(state) = worst else {
        if measured.found.is_empty() {
            let mut c = blank(check, State::Unproven);
            c.reason = Some("there was nothing to look at".into());
            return vec![c];
        }
        let mut c = blank(check, State::Passed);
        let taken = || measured.found.iter().filter(|f| f.nothing.is_none());
        let first = taken().next().and_then(|f| f.seen.clone());
        c.seen = first.filter(|s| taken().all(|f| f.seen.as_ref() == Some(s)));
        let note: Vec<String> = [nothing_note(&measured.found), measured.note.clone()]
            .into_iter()
            .flatten()
            .collect();
        let note = note.join(" ");
        c.note = note_of(check, Some(note.as_str()).filter(|n| !n.is_empty()), false);
        return vec![c];
    };
    let mut out: Vec<Check> = Vec::new();
    for f in measured.found.iter().filter(|f| f.state == state) {
        let same = out.iter().any(|c| {
            if state == State::Failed {
                c.page == f.page && c.seen == f.seen && c.place == f.place
            } else {
                c.reason == f.reason
            }
        });
        if same {
            continue;
        }
        let mut c = blank(check, state);
        c.page.clone_from(&f.page);
        c.width = f.width;
        c.seen.clone_from(&f.seen);
        c.place.clone_from(&f.place);
        c.reason.clone_from(&f.reason);
        c.note = note_of(check, measured.note.as_deref(), state == State::Failed);
        out.push(c);
    }
    out
}

/// Takes one code check's measurement.
pub(crate) fn measured(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    match measures::table(&check.measure) {
        _ if !check.examples.is_empty() => Measured::unmeasured(
            "wanted as an example; a program cannot measure against an example",
        ),
        _ if !check.parts.is_empty() => {
            Measured::unmeasured("wanted part by part; nobody measures parts yet")
        }
        _ if check.measure.is_empty() => Measured::unmeasured("the check names no measure"),
        None => Measured::unmeasured(format!("nobody measures {} yet", check.measure)),
        Some(_) if looked.pages.is_empty() => Measured::open("there is no page to measure"),
        Some(measure) => measure(check, looked),
    }
}

/// The pages on which the program could not read what is there, when that is all that keeps the
/// check open. Then it is a question for eyes. A failure needs none, and where a tool did not do
/// its part, the tool is what is missing.
pub(crate) fn for_eyes(measured: &Measured) -> Option<Vec<String>> {
    let open: Vec<&Found> = measured
        .found
        .iter()
        .filter(|f| f.state != State::Passed)
        .collect();
    if open.is_empty()
        || !open
            .iter()
            .all(|f| f.state == State::Unproven && f.for_eyes)
    {
        return None;
    }
    Some(open.iter().filter_map(|f| f.page.clone()).collect())
}

/// What a model or a person is asked: the design's question, or for a check of code the sentence
/// that says when it is kept. Yes always means kept.
pub(crate) fn question_of(check: &DesignCheck) -> String {
    if check.who == Who::Code && !check.kept.is_empty() {
        format!("Is this so: {}?", check.kept.trim_end_matches(['.', ' ']))
    } else if check.ask.is_empty() {
        check.how.clone()
    } else {
        check.ask.clone()
    }
}

/// A question for a model or a person: answered only by somebody allowed to, about this folder
/// and this design.
fn asked(check: &DesignCheck, answers: Option<&Answers>, digest: &str, design: &str) -> Check {
    // What only a person can say never holds a page up: a person's eye is worth more than a gate
    // that waits for it. It stands open in every report, and a person's "no" fails the page.
    let open_state = if check.who == Who::Person {
        State::Unmeasured
    } else {
        State::Unproven
    };
    let mut c = blank(check, open_state);
    let question = question_of(check);
    let who = if check.who == Who::Person {
        "a person"
    } else {
        "a model or a person"
    };
    let open = |why: &str| Some(format!("{why} Question for {who}: {question}"));
    let Some(a) = answers else {
        c.reason = open("Nobody has answered.");
        return c;
    };
    let Some(answer) = a.answers.iter().find(|x| x.id == check.id) else {
        c.reason = open("The answers leave this one out.");
        return c;
    };
    if a.digest != digest {
        c.reason = open("The answers were given about another state of the folder.");
        return c;
    }
    if a.design != design {
        c.reason = open("The answers were given about another design.");
        return c;
    }
    // A person may answer for a model, never a model for a person.
    if check.who == Who::Person && a.by.who != Who::Person {
        c.reason = open("Only a person may answer this.");
        return c;
    }
    c.judge = a.by.judge();
    let by = match &c.judge {
        Some(Judge::Model(m)) => format!("answered by {} {}", m.maker, m.model),
        _ => "answered by a person".to_owned(),
    };
    c.seen = serde_json::to_value(answer.answer).ok();
    c.note = Some(match &answer.note {
        Some(n) => format!("{by}: {n}"),
        None => by.clone(),
    });
    match answer.answer {
        Reply::Yes => c.state = State::Passed,
        Reply::No => {
            c.state = State::Failed;
            c.reason = Some(format!("{question} Answer: no."));
        }
        Reply::CannotTell => c.reason = open(&format!("Could not be told, {by}.")),
    }
    c
}

/// A check of code that the program could not read: the answer to its question where one was
/// given, else what the program found, with the question.
fn put_to_eyes(
    check: &DesignCheck,
    found: Measured,
    answers: Option<&Answers>,
    digest: &str,
    design: &str,
) -> Vec<Check> {
    let answered = asked(check, answers, digest, design);
    if answered.judge.is_some() {
        return vec![answered];
    }
    let mut out = entries(check, found);
    for c in &mut out {
        c.reason = Some(format!(
            "{}. {}",
            c.reason.as_deref().unwrap_or("not read"),
            answered.reason.as_deref().unwrap_or_default()
        ));
    }
    out
}

/// An answer never overrules a measurement.
fn refuse(check: &DesignCheck, entries: &[Check]) -> Result<(), Problem> {
    let why = if entries
        .iter()
        .any(|c| matches!(c.state, State::Passed | State::Failed))
    {
        "was decided by the program; an answer cannot overrule a measurement"
    } else if entries.iter().all(|c| c.state == State::Unmeasured) {
        "is not a question of this design"
    } else {
        // A tool did not do its part: the answer is left aside, the check stays unproven.
        return Ok(());
    };
    Err(unusable(format!("{} {why}", check.id)))
}

fn unusable(detail: String) -> Problem {
    Problem::new("answers", "The answers file cannot be used", detail)
}

fn design_checks(
    looked: &Looked<'_>,
    answers: Option<&Answers>,
    digest: &str,
) -> Result<Vec<Check>, Problem> {
    let design = looked.design;
    let design_digest = design.digest();
    let mut out = Vec::new();
    for check in &design.checks {
        if check.who != Who::Code {
            out.push(asked(check, answers, digest, &design_digest));
            continue;
        }
        let found = measured(check, looked);
        if for_eyes(&found).is_some() {
            out.extend(put_to_eyes(check, found, answers, digest, &design_digest));
            continue;
        }
        let entries = entries(check, found);
        // Answers about another folder or design are about another measurement.
        let answered = answers.is_some_and(|a| {
            a.digest == digest
                && a.design == design_digest
                && a.answers.iter().any(|x| x.id == check.id)
        });
        if answered {
            refuse(check, &entries)?;
        }
        out.extend(entries);
    }
    for u in &design.unchecked {
        out.push(Check::unmeasured(
            format!("cdsq.{}.{}", u.category, u.field),
            "set in the design, no check exists",
        ));
    }
    if design.checks.is_empty() && design.unchecked.is_empty() {
        out.push(Check::unproven(
            "cwbq.design",
            "the design file names nothing to check",
        ));
    }
    Ok(out)
}

fn static_faults(folder: &Folder, options: &Options, rendered: Vec<Check>) -> Vec<Check> {
    let mut out = Vec::new();
    let text: Vec<Check> = folder
        .pages()
        .iter()
        .flat_map(|p| faults::placeholders(p, &html::parse(folder.get(p).unwrap_or_default())))
        .collect();
    // The browser sees the same text again; only what a script added there is news.
    let known = |c: &Check| {
        c.id == "cwbq.placeholder"
            && c.state == State::Failed
            && text.iter().any(|t| t.page == c.page && t.seen == c.seen)
    };
    out.extend(rendered.into_iter().filter(|c| !known(c)));
    out.extend(text);
    if !out.iter().any(|c| c.id == "cwbq.placeholder") {
        out.push(Check::passed("cwbq.placeholder"));
    }
    let links = faults::links(folder, &options.served);
    if links.is_empty() {
        out.push(Check::passed("cwbq.link"));
    }
    out.extend(links);
    out
}

/// Loads every page on the screens of the fault rules and on those the design's measures need.
pub(crate) fn observe(
    origin: &str,
    pages: &[&str],
    design: Option<&Design>,
    options: &Options,
) -> Vec<PageSeen> {
    let mut views: Vec<_> = options
        .widths
        .iter()
        .flat_map(|&w| options.schemes.iter().map(move |&d| view(w, d)))
        .collect();
    for v in design.map(measures::views).unwrap_or_default() {
        if !views.contains(&v) {
            views.push(v);
        }
    }
    options
        .gather
        .pages(origin, pages, &views, &probe_options(design))
}

/// Checks the folder. An error means it could not be checked at all, which is no verdict.
pub fn check(
    dir: &Path,
    design: Option<&Design>,
    answers: Option<&Answers>,
    options: &Options,
) -> Result<Report, Problem> {
    let folder = Arc::new(Folder::read(dir)?);
    let digest = folder.digest();
    if let Some(a) = answers.filter(|a| design.is_none_or(|d| d.digest() == a.design)) {
        let unknown = a
            .answers
            .iter()
            .find(|x| !design.is_some_and(|d| d.checks.iter().any(|c| c.id == x.id)));
        if let Some(x) = unknown {
            return Err(unusable(format!(
                "{} is not a question of this design",
                x.id
            )));
        }
    }
    let pages = folder.pages();
    let server = Server::start(folder.clone())?;
    let origin = server.origin();
    let seen = observe(&origin, &pages, design, options);

    let mut origins = BTreeSet::new();
    let mut checks = if pages.is_empty() {
        // Nothing to look at is not the same as nothing wrong.
        let mut out = vec![Check::failed("cwbq.page", "the folder holds no .html page")];
        for rule in rendered::RULES.iter().chain(&["cwbq.link"]) {
            out.push(Check::unproven(*rule, "there is no page to look at"));
        }
        out
    } else {
        let axe = options.gather.axe_source().map(|_| ());
        let (found, asked_hosts) = rendered::faults(&origin, &seen, &options.widths, &axe);
        origins = asked_hosts;
        static_faults(&folder, options, found)
    };
    let (scanned, allowed) = scanners::check(&folder, &options.scanners, options.gather.step * 4);
    checks.extend(scanned);

    match design {
        None => checks.push(Check::unproven(
            "cwbq.design",
            "no design was given, so nothing was compared with one",
        )),
        Some(design) => {
            let pages = designed(&seen);
            let looked = Looked {
                folder: &folder,
                design,
                pages: &pages,
                origin: &origin,
            };
            checks.extend(design_checks(&looked, answers, &digest)?);
        }
    }
    drop(server);

    // The scanners read the folder from disk, later than the pages were read.
    if Folder::read(dir)?.digest() != digest {
        return Err(Problem::new(
            "folder",
            "The folder cannot be checked",
            "it changed while it was being checked",
        ));
    }
    checks.sort_by_key(|c| !c.id.starts_with("cwbq."));
    let ids = |state| {
        let mut out: Vec<String> = Vec::new();
        for c in checks.iter().filter(|c| c.state == state) {
            if !out.contains(&c.id) {
                out.push(c.id.clone());
            }
        }
        out
    };
    // As told, used or not, so that nobody excuses a path quietly.
    let served: BTreeSet<&String> = options.served.iter().collect();
    Ok(Report {
        contract: CONTRACT,
        tool: Tool {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
        },
        folder: FolderInfo {
            digest,
            digest_is: DIGEST_IS.into(),
            files: folder.len(),
        },
        design: design.map(Design::info),
        verdict: verdict(&checks),
        unproven: ids(State::Unproven),
        unmeasured: ids(State::Unmeasured),
        checks,
        origins: origins.into_iter().collect(),
        served: served.into_iter().cloned().collect(),
        allowed,
    })
}
