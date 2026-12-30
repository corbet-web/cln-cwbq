//! Landmarks and text alternatives, from what axe-core found on every screen.

use std::collections::BTreeSet;

use super::{Found, Looked, Measured};
use crate::design::DesignCheck;
use crate::gather::PageSeen;
use crate::report::State;

/// Which pages break one of these axe-core rules.
fn axe_rules(
    looked: &Looked<'_>,
    rules: &[&str],
    also: impl Fn(&PageSeen) -> Vec<String>,
) -> Measured {
    looked
        .pages
        .iter()
        .map(|page| {
            let mut broken = BTreeSet::new();
            let mut open = None;
            for shot in &page.shots {
                match &shot.probe {
                    Ok(probe) => match &probe.axe {
                        Some(found) => {
                            for v in found.iter().filter(|v| rules.contains(&v.id.as_str())) {
                                broken.insert(format!("{} at {}", v.id, v.first));
                            }
                        }
                        None => {
                            open = Some(
                                probe
                                    .axe_error
                                    .clone()
                                    .map_or("axe-core is not available".into(), |e| {
                                        format!("axe-core did not run: {e}")
                                    }),
                            );
                        }
                    },
                    Err(e) => open = Some(e.clone()),
                }
            }
            broken.extend(also(page));
            let mut f = if !broken.is_empty() {
                Found::broken(
                    broken.into_iter().collect::<Vec<_>>().join("; "),
                    "axe-core finds a violation",
                )
            } else if let Some(why) = open {
                Found::open(why)
            } else {
                Found::kept("no violation")
            };
            f.page = Some(page.page.clone());
            f
        })
        .collect::<Vec<_>>()
        .into()
}

/// `cdsq.web.whole.web.landmarks`.
pub fn landmarks(_: &DesignCheck, looked: &Looked<'_>) -> Measured {
    axe_rules(
        looked,
        &[
            "landmark-one-main",
            "landmark-no-duplicate-banner",
            "landmark-no-duplicate-contentinfo",
            "landmark-no-duplicate-main",
            "landmark-unique",
            "region",
            "page-has-heading-one",
            "heading-order",
        ],
        |_| Vec::new(),
    )
}

/// `cdsq.web.whole.web.alt_text`.
pub fn alt_text(_: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let mut measured = axe_rules(looked, &["image-alt", "input-image-alt"], |page| {
        page.shots
            .iter()
            .filter_map(|s| s.probe.as_ref().ok())
            .flat_map(|p| p.blank_alt.iter())
            .map(|i| format!("alt of only spaces on {i}"))
            .collect()
    });
    for f in &mut measured.found {
        if f.state == State::Failed {
            f.reason = Some("a picture has no usable text alternative".into());
        } else if f.state == State::Passed
            && looked
                .pages
                .iter()
                .filter(|p| f.page.as_ref() == Some(&p.page))
                .flat_map(|p| &p.shots)
                .all(|s| s.probe.as_ref().is_ok_and(|p| p.images == 0))
        {
            f.seen = None;
            f.nothing = Some("picture");
        }
    }
    measured
}
