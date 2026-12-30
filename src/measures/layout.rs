//! Widths, lines, sections, reflow and pointer targets.

use super::{
    DESK, Found, Looked, Measured, content_view, number, on_screens, on_view, prose_view, range,
    unreadable,
};
use crate::design::DesignCheck;
use crate::gather::view;

/// `cdsq.web.content-width`: within 2 px.
pub fn content_width(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let Some(wanted) = number(check.value.as_ref()) else {
        return unreadable(check);
    };
    on_view(looked, content_view(wanted), |_, shot, probe| {
        Found::judge(
            (probe.container - wanted).abs() <= 2.0,
            format!("{}px in a {}px window", probe.container, shot.view.width),
            format!("the main container is not {wanted}px wide"),
        )
    })
    .into()
}

/// `cdsq.web.measure`: the median line of running prose.
pub fn line_measure(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let Some((min, max)) = range(check.value.as_ref()) else {
        return unreadable(check);
    };
    on_view(looked, prose_view(looked.design), |_, _, probe| {
        match &probe.lines {
            Some(l) => Found::judge(
                l.median >= min && l.median <= max,
                format!(
                    "median {} characters a line, over {} full lines",
                    l.median, l.n
                ),
                format!("lines of running prose should hold {min} to {max} characters"),
            ),
            // No full line. Short texts cannot break the measure; a long one that does not wrap,
            // or text outside paragraphs, is there and is not read.
            None if probe.longest_line <= max && probe.loose_prose <= max => {
                Found::nothing(if probe.prose_chars == 0 && probe.longest_line == 0.0 {
                    "running text"
                } else {
                    "running text long enough to wrap"
                })
            }
            None => Found::unread(
                "there is running text, but no paragraph wraps to a second line to be counted",
            ),
        }
    })
    .into()
}

/// `cdsq.web.section-budget`: body sections of `<main>`, the opening one not counted.
pub fn section_count(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let Some((min, max)) = range(check.value.as_ref()) else {
        return unreadable(check);
    };
    on_view(looked, view(DESK, false), |_, _, probe| {
        match probe.sections {
            Some(n) => Found::judge(
                n as f64 >= min && n as f64 <= max,
                n,
                format!("the page should have {min} to {max} body sections"),
            ),
            None if !probe.has_main => {
                Found::unread("the page has no <main>, so its body sections cannot be told")
            }
            None => Found::unread("<main> has no sections that can be told apart"),
        }
    })
    .into()
}

/// `cdsq.web.whole.web.reflow`: 320 px, a phone and a desktop.
pub fn reflow(_: &DesignCheck, looked: &Looked<'_>) -> Measured {
    on_screens(
        looked,
        |v| !v.dark && [320, 390, DESK].contains(&v.width),
        |_, shot, probe| {
            let mut broken = Vec::new();
            if probe.scroll_width > f64::from(shot.view.width) + 1.0 {
                broken.push(format!("{}px wide", probe.scroll_width));
            }
            broken.extend(probe.overlaps.iter().cloned());
            broken.extend(probe.clipped.iter().cloned());
            broken.extend(
                probe
                    .broken_images
                    .iter()
                    .map(|i| format!("{i} does not load")),
            );
            broken.extend(
                probe
                    .failed_sheets
                    .iter()
                    .map(|s| format!("style sheet {s} does not load")),
            );
            Found::judge(
                broken.is_empty(),
                if broken.is_empty() {
                    "reflows".to_owned()
                } else {
                    broken.join("; ")
                },
                format!("the page does not reflow at {}px", shot.view.width),
            )
        },
    )
    .into()
}

/// `cdsq.ui.target-size`. A size of 0 is for cell grids worked by keyboard only.
pub fn target_size(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let Some(size) = number(check.value.as_ref()) else {
        return unreadable(check);
    };
    if size <= 0.0 {
        return Measured {
            found: vec![Found::kept("target size 0: nothing to measure")],
            note: None,
        };
    }
    let found = on_screens(
        looked,
        |_| true,
        |_, _, probe| match probe.targets.iter().find(|t| t.w.min(t.h) < size - 0.5) {
            Some(t) => Found::broken(
                format!("{} is {}x{}px", t.el, t.w.round(), t.h.round()),
                format!("a pointer target is smaller than {size}px"),
            ),
            None if probe.targets.is_empty() => Found::nothing("pointer target"),
            None => Found::kept("all pointer targets are large enough"),
        },
    );
    Measured {
        found,
        note: Some("links inside a sentence are excepted, as in WCAG 2.5.8; invisible hit padding made with pseudo-elements is not counted".into()),
    }
}
