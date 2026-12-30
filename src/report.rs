//! The report: every check with its answer, and the verdict that follows from them.

use caie::Judge;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The version of the report, design answers and questions written and read here.
pub const CONTRACT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Passed,
    Failed,
    /// Somebody could have looked and did not: a tool that is missing, a question without an
    /// answer, no design. Never counted as passed.
    Unproven,
    /// Nobody can look yet: the measure is not built, or needs something no run of ours has.
    /// Said, and left out of the verdict: a design would otherwise never pass.
    Unmeasured,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    #[default]
    Code,
    Model,
    Person,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    pub state: State,
    pub who: Who,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub wanted: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub seen: Option<Value>,
    #[serde(rename = "where", skip_serializing_if = "Option::is_none", default)]
    pub place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub note: Option<String>,
    /// Who answered, where the program did not judge itself. For `judged.json`, not the report.
    #[serde(skip)]
    pub judge: Option<Judge>,
    /// Our own tool that is why this stayed unproven. For `judged.json`, not the report.
    #[serde(skip)]
    pub tool: Option<&'static str>,
}

impl Check {
    pub fn new(id: impl Into<String>, state: State) -> Self {
        Self {
            id: id.into(),
            state,
            who: Who::Code,
            page: None,
            width: None,
            wanted: None,
            seen: None,
            place: None,
            reason: None,
            note: None,
            judge: None,
            tool: None,
        }
    }

    pub fn passed(id: impl Into<String>) -> Self {
        Self::new(id, State::Passed)
    }

    pub fn unproven(id: impl Into<String>, reason: impl Into<String>) -> Self {
        let mut c = Self::new(id, State::Unproven);
        c.reason = Some(reason.into());
        c
    }

    /// Unproven because `tool`, one of ours, did not do its part.
    pub fn untooled(id: impl Into<String>, tool: &'static str, reason: impl Into<String>) -> Self {
        let mut c = Self::unproven(id, reason);
        c.tool = Some(tool);
        c
    }

    pub fn unmeasured(id: impl Into<String>, reason: impl Into<String>) -> Self {
        let mut c = Self::new(id, State::Unmeasured);
        c.reason = Some(reason.into());
        c
    }

    pub fn failed(id: impl Into<String>, reason: impl Into<String>) -> Self {
        let mut c = Self::new(id, State::Failed);
        c.reason = Some(reason.into());
        c
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FolderInfo {
    pub digest: String,
    pub digest_is: String,
    pub files: usize,
}

/// The design the folder was held against, as the design file gave it, so that a pass for an
/// older design can be seen to be one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignInfo {
    pub kind: Value,
    pub entries: Value,
    pub provenance: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub contract: u32,
    pub tool: Tool,
    pub folder: FolderInfo,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub design: Option<DesignInfo>,
    pub verdict: State,
    pub unproven: Vec<String>,
    pub unmeasured: Vec<String>,
    pub checks: Vec<Check>,
    pub origins: Vec<String>,
    /// The paths given with `--served`: the host answers them itself, so links to them were kept.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub served: Vec<String>,
    /// What an `@allow-line` of the patterns file let through, as `path:line: kind`. Never the
    /// text or the pattern: both are private.
    #[serde(default)]
    pub allowed: Vec<String>,
}

/// One failed check fails the folder; otherwise one unproven leaves it unproven. A report in
/// which nothing passed is unproven too: nothing was looked at.
pub fn verdict(checks: &[Check]) -> State {
    let has = |s| checks.iter().any(|c| c.state == s);
    if has(State::Failed) {
        State::Failed
    } else if !has(State::Passed) || has(State::Unproven) {
        State::Unproven
    } else {
        State::Passed
    }
}

/// What a builder does about a failure.
fn advice(c: &Check) -> &str {
    match c.id.as_str() {
        "cwbq.page" => "put the finished pages into the folder",
        "cwbq.placeholder" => "write the real text in its place",
        "cwbq.link" => "correct the address, add the file, or add a line to _redirects",
        "cwbq.leak" => "take the private string out of the folder",
        "cwbq.secret" => "take the secret out and replace it; it must be treated as known",
        "cwbq.overflow" => "let the content shrink or wrap at this width",
        "cwbq.offscreen" => "keep the element inside the window",
        "cwbq.empty" => "fill the section or remove it",
        "cwbq.image" => "correct the picture's address or file",
        "cwbq.a11y" => "repair what axe-core names",
        "cwbq.console" => "repair the script error",
        "cwbq.request" => "correct the address or add the file",
        "cwbq.csp" => "allow exactly this in the policy of _headers, or stop loading it",
        _ => c
            .note
            .as_deref()
            .unwrap_or("change the page so that it keeps the design"),
    }
}

fn line(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

impl Report {
    /// For a person: what failed and what to do, then what is unproven, then one line for the rest.
    pub fn text(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let of = |s| self.checks.iter().filter(move |c| c.state == s);
        for c in of(State::Failed) {
            let at = match (&c.page, c.width) {
                (Some(p), Some(w)) => format!("  {p} at {w}px"),
                (Some(p), None) => format!("  {p}"),
                _ => String::new(),
            };
            let _ = writeln!(out, "FAILED    {}{at}", c.id);
            if let Some(r) = &c.reason {
                let _ = writeln!(out, "          {r}");
            }
            if let Some(w) = &c.wanted {
                let _ = writeln!(out, "          wanted: {}", line(w));
            }
            if let Some(s) = &c.seen {
                let _ = writeln!(out, "          seen:   {}", line(s));
            }
            if let Some(p) = &c.place {
                let _ = writeln!(out, "          where:  {p}");
            }
            let _ = writeln!(out, "          to do:  {}", advice(c));
        }
        for c in of(State::Unproven) {
            let reason = c.reason.as_deref().unwrap_or("nobody looked");
            let _ = writeln!(out, "UNPROVEN  {}: {reason}", c.id);
        }
        let count = |s| of(s).count();
        let open = |who_says: bool, words: &str| {
            let mut ids: Vec<&str> = Vec::new();
            for c in of(State::Unmeasured).filter(|c| (c.who == Who::Person) == who_says) {
                if !ids.contains(&c.id.as_str()) {
                    ids.push(&c.id);
                }
            }
            if ids.is_empty() {
                String::new()
            } else {
                format!(", {} that {words}: {}", ids.len(), ids.join(", "))
            }
        };
        let unmeasured =
            open(true, "only a person can say") + &open(false, "nobody can measure yet");
        let _ = writeln!(
            out,
            "{}: {} failed, {} unproven, {} passed{unmeasured}; {} files, digest {}",
            match self.verdict {
                State::Passed => "PASSED",
                State::Failed => "FAILED",
                // The verdict is never `unmeasured`.
                State::Unproven | State::Unmeasured => "UNPROVEN",
            },
            count(State::Failed),
            count(State::Unproven),
            count(State::Passed),
            self.folder.files,
            self.folder.digest
        );
        if !self.origins.is_empty() {
            let _ = writeln!(out, "Asked other hosts: {}", self.origins.join(", "));
        }
        if !self.allowed.is_empty() {
            let _ = writeln!(
                out,
                "Allowed by the pattern file: {}",
                self.allowed.join(", ")
            );
        }
        if !self.served.is_empty() {
            let _ = writeln!(
                out,
                "Answered by the host (--served): {}",
                self.served.join(", ")
            );
        }
        out
    }
}
