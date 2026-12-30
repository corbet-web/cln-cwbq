//! What a person or a model hands in: the design file (`cds checks --json`) and the answers to
//! its questions.

use caie::{Judge, JudgeKind, JudgeModel};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::problem::Problem;
use crate::report::{CONTRACT, DesignInfo, Who};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct DesignCheck {
    pub id: String,
    pub category: String,
    pub entry: Value,
    pub field: String,
    pub value: Option<Value>,
    pub unit: Option<String>,
    /// Instead of `value`, where an example wins over a value.
    pub examples: Vec<Value>,
    /// Instead of `value`, for the fields of an outline or a story: what each part wants.
    pub parts: Vec<Value>,
    pub who: Who,
    pub how: String,
    pub ask: String,
    pub measure: String,
    pub tool: String,
    pub kept: String,
    pub reason: String,
}

impl DesignCheck {
    /// What was asked for, however the design says it: a value, examples or parts. A check of the
    /// whole work has none of the three.
    pub fn wanted(&self) -> Option<Value> {
        if !self.examples.is_empty() {
            Some(json!({ "examples": self.examples }))
        } else if !self.parts.is_empty() {
            Some(json!({ "parts": self.parts }))
        } else {
            self.value.clone()
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Unchecked {
    pub category: String,
    pub field: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Design {
    pub contract: u32,
    pub kind: Value,
    pub provenance: Value,
    pub checks: Vec<DesignCheck>,
    pub unchecked: Vec<Unchecked>,
}

impl Design {
    pub fn parse(text: &str) -> Result<Self, Problem> {
        let fail = |why: String| Problem::new("design", "The design file cannot be used", why);
        let design: Self = serde_json::from_str(text).map_err(|e| fail(e.to_string()))?;
        if design.contract != CONTRACT {
            return Err(fail(format!(
                "contract {} is not the contract {CONTRACT} this program reads",
                design.contract
            )));
        }
        if let Some(c) = design.checks.iter().find(|c| c.id.is_empty()) {
            return Err(fail(format!("a check of {:?} has no id", c.category)));
        }
        Ok(design)
    }

    pub fn info(&self) -> DesignInfo {
        let mut entries: Vec<&Value> = Vec::new();
        for c in &self.checks {
            if !c.entry.is_null() && !entries.contains(&&c.entry) {
                entries.push(&c.entry);
            }
        }
        DesignInfo {
            kind: self.kind.clone(),
            entries: Value::Array(entries.into_iter().cloned().collect()),
            provenance: self.provenance.clone(),
        }
    }

    /// Names what was asked for, so that answers given about another design are seen to be.
    /// The checks as JSON with sorted keys, one a line, sorted: their order in the file and its
    /// spacing do not change the name.
    pub fn digest(&self) -> String {
        let mut lines: Vec<String> = self
            .checks
            .iter()
            .filter_map(|c| serde_json::to_value(c).ok())
            .map(|v| v.to_string())
            .collect();
        lines.sort_unstable();
        let mut hash = Sha256::new();
        for line in lines {
            hash.update(line.as_bytes());
            hash.update(b"\n");
        }
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The wanted value of a field, whoever checks it: some measures need their neighbours.
    pub fn value_of(&self, category: &str, field: &str) -> Option<&Value> {
        self.checks
            .iter()
            .find(|c| c.category == category && c.field == field)
            .and_then(|c| c.value.as_ref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Yes,
    No,
    CannotTell,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub id: String,
    pub answer: Reply,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct By {
    pub who: Who,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl By {
    /// Who judged, in the form `judged.json` says it. `None` unless a person, or a model with
    /// its maker and name, and nothing besides.
    pub fn judge(&self) -> Option<Judge> {
        let said = |s: &Option<String>| s.as_ref().filter(|s| !s.trim().is_empty()).cloned();
        match self.who {
            Who::Person if self.maker.is_none() && self.model.is_none() => {
                Some(Judge::Kind(JudgeKind::Person))
            }
            Who::Model => Some(Judge::Model(JudgeModel {
                maker: said(&self.maker)?,
                model: said(&self.model)?,
            })),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    pub contract: u32,
    pub digest: String,
    /// The design the questions came from, as `questions.json` names it.
    pub design: String,
    pub by: By,
    pub answers: Vec<Answer>,
}

impl Answers {
    pub fn parse(text: &str) -> Result<Self, Problem> {
        let fail = |why: String| Problem::new("answers", "The answers file cannot be used", why);
        let a: Self = serde_json::from_str(text).map_err(|e| fail(e.to_string()))?;
        if a.contract != CONTRACT {
            return Err(fail(format!(
                "contract {} is not the contract {CONTRACT} this program reads",
                a.contract
            )));
        }
        if a.by.judge().is_none() {
            return Err(fail(
                "\"by\" is {\"who\":\"person\"} or {\"who\":\"model\",\"maker\":…,\"model\":…}"
                    .into(),
            ));
        }
        for (i, x) in a.answers.iter().enumerate() {
            if a.answers[..i].iter().any(|y| y.id == x.id) {
                return Err(fail(format!("{} is answered twice", x.id)));
            }
        }
        Ok(a)
    }
}
