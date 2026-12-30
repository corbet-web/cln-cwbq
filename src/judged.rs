//! `judged.json`: one line beside the report, so that whoever collects results can learn which
//! model makes good pages. The line and its rules are `caie`'s, the same for every quality gate;
//! here is only how a report becomes one: which reason, whose cause, which parts.

use anyhow::Result;
use caie::{
    Cause, CheckResult, Gate, GateCheck, JUDGED_VERSION, Judge, JudgeKind, JudgedEvent, Judgement,
    MadeBy, Part, Piece, Reason,
};
use serde_json::{Map, Value};

use crate::design::Design;
use crate::report::{Check, Report, State};

pub const FILE: &str = "judged.json";
const GATE: &str = "corbet-web/cwbq";

/// The commit this program was built from. `None` when the build could not tell: then there is
/// no line, because a changed gate may judge the same piece otherwise.
pub const BUILT_FROM: Option<&str> = option_env!("CWBQ_BUILT_FROM");

/// What the caller says about the piece. What is not said is left out of the line, never guessed.
#[derive(Debug, Clone, Default)]
pub struct Told {
    /// `<org>/<repo>`.
    pub place: String,
    /// `web.page` unless said otherwise.
    pub kind: Option<String>,
    pub previous: Option<String>,
    pub request_id: Option<String>,
    pub maker: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
}

fn said(state: State) -> CheckResult {
    match state {
        State::Passed => CheckResult::Passed,
        State::Failed => CheckResult::Failed,
        // The line knows no `unmeasured`; beside a result of `passed` it says the same thing:
        // nobody could tell, and it did not count.
        State::Unproven | State::Unmeasured => CheckResult::Unproven,
    }
}

/// Each check once, however many pages it was found on, with the worst it got.
fn checks(all: &[Check]) -> Vec<GateCheck> {
    let rank = |r| match r {
        CheckResult::Failed => 2,
        CheckResult::Unproven => 1,
        CheckResult::Passed => 0,
    };
    let mut out: Vec<GateCheck> = Vec::new();
    for c in all {
        let result = said(c.state);
        match out.iter_mut().find(|o| o.id == c.id) {
            Some(one) => {
                if rank(result) > rank(one.result) {
                    one.result = result;
                }
                one.judge = one.judge.take().or_else(|| c.judge.clone());
            }
            None => out.push(GateCheck {
                id: c.id.clone(),
                result,
                judge: c.judge.clone(),
                extra: Map::new(),
            }),
        }
    }
    out
}

/// Why the line says `failed` or `void`. A failure is the page's; what stayed open is ours, so
/// that nobody is marked down for a tool we did not have.
fn reasons(all: &[Check], result: Judgement) -> Vec<Reason> {
    let (state, cause) = match result {
        Judgement::Passed => return Vec::new(),
        Judgement::Failed => (State::Failed, Cause::Model),
        Judgement::Void => (State::Unproven, Cause::Ours),
    };
    let reason = |code: &str, check: Option<&str>| Reason {
        code: code.to_owned(),
        cause,
        check: check.map(str::to_owned),
        extra: Map::new(),
    };
    let mut out: Vec<Reason> = Vec::new();
    for c in all.iter().filter(|c| c.state == state) {
        let code = match cause {
            Cause::Ours => c.tool.unwrap_or("unproven"),
            _ => &c.id,
        };
        let new = reason(code, Some(&c.id));
        if !out.contains(&new) {
            out.push(new);
        }
    }
    // A report in which nothing passed and nothing stayed open is still not judged.
    if out.is_empty() {
        out.push(reason("unproven", None));
    }
    out
}

/// One part for each entry of the design, `<piece>:<entry>`, and one for the checks.
fn parts(design: &Design) -> Vec<Part> {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let part = |role: &str, id: String, commit: String| Part {
        role: role.to_owned(),
        id,
        commit: Some(commit),
        extra: Map::new(),
    };
    let mut out = Vec::new();
    for (category, described) in design.provenance["entries"]
        .as_object()
        .into_iter()
        .flatten()
    {
        let (Some(piece), Some(commit)) = (text(&described["piece"]), text(&described["commit"]))
        else {
            continue;
        };
        // The entry's name is on the checks of its category; a client's or a campaign's
        // decisions have none, and then the piece stands alone.
        let entry = design
            .checks
            .iter()
            .filter(|c| &c.category == category)
            .find_map(|c| c.entry.as_str());
        let id = match entry {
            Some(entry) => format!("{piece}:{entry}"),
            None => piece,
        };
        out.push(part("design", id, commit));
    }
    let cdsq = &design.provenance["cdsq"];
    if let (Some(id), Some(commit)) = (text(&cdsq["piece"]), text(&cdsq["commit"])) {
        out.push(part("checks", id, commit));
    }
    out
}

/// The line for a report, made by the gate built from `commit`. An error says which of `caie`'s
/// rules what was told or read would break.
pub fn judged(
    report: &Report,
    design: Option<&Design>,
    told: &Told,
    commit: &str,
) -> Result<JudgedEvent> {
    let result = match report.verdict {
        State::Passed => Judgement::Passed,
        State::Failed => Judgement::Failed,
        State::Unproven | State::Unmeasured => Judgement::Void,
    };
    let made_by =
        (told.maker.is_some() || told.model.is_some() || told.session.is_some()).then(|| MadeBy {
            maker: told.maker.clone(),
            model: told.model.clone(),
            session_id: told.session.clone(),
            extra: Map::new(),
        });
    let line = JudgedEvent {
        event: "judged".into(),
        version: JUDGED_VERSION,
        // Whoever records the line into a journal stamps it.
        ts: None,
        gate: Gate {
            name: GATE.into(),
            commit: Some(commit.to_owned()),
            extra: Map::new(),
        },
        // Answers taken in keep their own judge on their check; the line itself is the program's.
        judge: Judge::Kind(JudgeKind::Code),
        piece: Piece {
            place: told.place.clone(),
            kind: told.kind.clone().unwrap_or_else(|| "web.page".into()),
            digest: Some(format!("sha256:{}", report.folder.digest)),
            id: None,
            previous: told.previous.clone(),
            extra: Map::new(),
        },
        result,
        reasons: reasons(&report.checks, result),
        checks: checks(&report.checks),
        request_id: told.request_id.clone(),
        made_by,
        parts: design.map(parts).unwrap_or_default(),
        target: None,
        from_event: None,
        extra: Map::new(),
    };
    line.validate()?;
    Ok(line)
}
