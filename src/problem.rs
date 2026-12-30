//! Why the check could not run at all, as an RFC 9457 problem. It is not a verdict: a folder that
//! could not be checked has neither passed nor failed, and the program ends with exit code 2.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// `urn:cwbq:<kind>`: stable, so that a caller can tell kinds apart without reading prose.
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub detail: String,
}

impl Problem {
    pub fn new(kind: &str, title: &str, detail: impl Into<String>) -> Self {
        Self {
            kind: format!("urn:cwbq:{kind}"),
            title: title.into(),
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.title, self.detail)
    }
}

impl std::error::Error for Problem {}
