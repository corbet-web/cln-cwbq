//! The design half: a table from the measure a check names to the function that takes it. A
//! measure that is not in the table is unmeasured, never passed. A measure that is there but
//! could not read a page leaves the check unproven.

mod access;
mod colour;
mod delivery;
mod layout;
mod sharing;

use serde_json::Value;

use crate::browser::load::View;
use crate::design::{Design, DesignCheck};
use crate::folder::Folder;
use crate::gather::{PageSeen, Probe, Shot, view};
use crate::report::State;

/// What a measure may look at.
pub struct Looked<'a> {
    pub folder: &'a Folder,
    pub design: &'a Design,
    /// The pages the design is held against.
    pub pages: &'a [&'a PageSeen],
    pub origin: &'a str,
}

/// One page's answer to one check.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub page: Option<String>,
    pub width: Option<u32>,
    pub state: State,
    pub seen: Option<Value>,
    pub place: Option<String>,
    /// Why it failed or stayed unproven, in plain words.
    pub reason: Option<String>,
    /// The page was looked at and holds nothing of this kind (`running text`, `picture`): it
    /// passes, and the report says that nothing was measured.
    pub nothing: Option<&'static str>,
    /// There is something and the program cannot read it: a question for eyes.
    pub for_eyes: bool,
}

impl Found {
    pub fn kept(seen: impl Into<Value>) -> Self {
        Self::of(State::Passed, Some(seen.into()), None)
    }

    pub fn broken(seen: impl Into<Value>, reason: impl Into<String>) -> Self {
        Self::of(State::Failed, Some(seen.into()), Some(reason.into()))
    }

    /// Nobody looked: the browser or a tool did not do its part.
    pub fn open(reason: impl Into<String>) -> Self {
        Self::of(State::Unproven, None, Some(reason.into()))
    }

    /// Looked at, and there is something the program cannot read. It stays unproven until a
    /// model or a person has looked.
    pub fn unread(reason: impl Into<String>) -> Self {
        let mut found = Self::open(reason);
        found.for_eyes = true;
        found
    }

    /// Looked at, and there is nothing the check applies to.
    pub fn nothing(what: &'static str) -> Self {
        let mut found = Self::of(State::Passed, None, None);
        found.nothing = Some(what);
        found
    }

    /// Nobody can measure this yet, on this page or any other.
    pub fn unmeasured(reason: impl Into<String>) -> Self {
        Self::of(State::Unmeasured, None, Some(reason.into()))
    }

    /// Passed when `good`.
    pub fn judge(good: bool, seen: impl Into<Value>, reason: impl Into<String>) -> Self {
        if good {
            Self::kept(seen)
        } else {
            Self::broken(seen, reason)
        }
    }

    fn of(state: State, seen: Option<Value>, reason: Option<String>) -> Self {
        Self {
            page: None,
            width: None,
            state,
            seen,
            place: None,
            reason,
            nothing: None,
            for_eyes: false,
        }
    }
}

#[derive(Debug, Default)]
pub struct Measured {
    pub found: Vec<Found>,
    /// How it was counted or what was left out.
    pub note: Option<String>,
}

impl From<Vec<Found>> for Measured {
    fn from(found: Vec<Found>) -> Self {
        Self { found, note: None }
    }
}

impl Measured {
    pub fn open(reason: impl Into<String>) -> Self {
        vec![Found::open(reason)].into()
    }

    pub fn unmeasured(reason: impl Into<String>) -> Self {
        vec![Found::unmeasured(reason)].into()
    }
}

pub type Measure = fn(&DesignCheck, &Looked<'_>) -> Measured;

pub fn table(name: &str) -> Option<Measure> {
    Some(match name {
        "layout.content_width" => layout::content_width,
        "layout.target_size" => layout::target_size,
        "type.line_measure" => layout::line_measure,
        "web.section_count" => layout::section_count,
        "web.reflow" => layout::reflow,
        "colour.srgb" => colour::srgb,
        "colour.polarity" => colour::polarity,
        "colour.contrast" => colour::contrast,
        "colour.contrast_composited" => colour::contrast_composited,
        "type.font_family" => colour::font_family,
        "type.font_size" => colour::font_size,
        "web.transfer_kb" => delivery::transfer_kb,
        "web.font_loading" => delivery::font_loading,
        "web.share_card" => sharing::share_card,
        "web.machine_views" => sharing::machine_views,
        "web.landmarks" => access::landmarks,
        "web.alt_text" => access::alt_text,
        "web.vitals" => |_, _| {
            Measured::unmeasured(
                "web.vitals needs Lighthouse's throttled runs; no honest number without it",
            )
        },
        _ => return None,
    })
}

pub fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// `[min, max]`, as `cds checks` writes a range.
pub fn range(v: Option<&Value>) -> Option<(f64, f64)> {
    match v?.as_array()?.as_slice() {
        [a, b] => Some((number(Some(a))?, number(Some(b))?)),
        _ => None,
    }
}

pub fn texts(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn unreadable(check: &DesignCheck) -> Measured {
    vec![Found::unread(format!(
        "the wanted value of {}.{} is not one this measure can read: {}",
        check.category,
        check.field,
        check.value.as_ref().unwrap_or(&Value::Null)
    ))]
    .into()
}

/// The desktop on which the design is judged.
pub const DESK: u32 = 1280;

/// The design's own choice of light or dark ground, and so the scheme its colours are read in.
pub fn dark(design: &Design) -> bool {
    ["look", "brand"]
        .iter()
        .find_map(|c| design.value_of(c, "polarity").and_then(Value::as_str))
        == Some("dark")
}

pub fn content_view(width: f64) -> View {
    // A viewport well wider than the container, so that the container shows its own width.
    view((width + 160.0).clamp(1440.0, 8000.0) as u32, false)
}

pub fn prose_view(design: &Design) -> View {
    let width = number(design.value_of("web", "content-width")).unwrap_or(0.0);
    view(width.clamp(f64::from(DESK), 8000.0) as u32, false)
}

/// The screens the design's measures need, beyond those of the fault rules.
pub fn views(design: &Design) -> Vec<View> {
    let mut out = Vec::new();
    for c in &design.checks {
        let wanted: Vec<View> = match c.measure.as_str() {
            "layout.content_width" => number(c.value.as_ref())
                .map(content_view)
                .into_iter()
                .collect(),
            "type.line_measure" => vec![prose_view(design)],
            "web.reflow" => vec![view(320, false), view(390, false), view(DESK, false)],
            "colour.contrast" | "colour.contrast_composited" => {
                vec![view(DESK, false), view(DESK, true)]
            }
            "colour.srgb" | "colour.polarity" | "type.font_family" | "type.font_size" => {
                vec![view(DESK, dark(design))]
            }
            "web.section_count" | "web.transfer_kb" | "web.font_loading" => {
                vec![view(DESK, false)]
            }
            _ => Vec::new(),
        };
        for v in wanted {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// Asks every page on the screens `pick` chooses.
pub fn on_screens(
    looked: &Looked<'_>,
    pick: impl Fn(View) -> bool,
    judge: impl Fn(&PageSeen, &Shot, &Probe) -> Found,
) -> Vec<Found> {
    let mut out = Vec::new();
    for page in looked.pages {
        let before = out.len();
        for shot in page.shots.iter().filter(|s| pick(s.view)) {
            let mut found = match &shot.probe {
                Ok(probe) => judge(page, shot, probe),
                Err(e) => Found::open(e.clone()),
            };
            found.page = Some(page.page.clone());
            found.width = Some(shot.view.width);
            out.push(found);
        }
        if out.len() == before {
            let mut found = Found::open("the page was not looked at on the screen this needs");
            found.page = Some(page.page.clone());
            out.push(found);
        }
    }
    out
}

pub fn on_view(
    looked: &Looked<'_>,
    at: View,
    judge: impl Fn(&PageSeen, &Shot, &Probe) -> Found,
) -> Vec<Found> {
    on_screens(looked, |v| v == at, judge)
}
