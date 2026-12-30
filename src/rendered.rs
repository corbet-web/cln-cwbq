//! The faults only a browser shows: layout, pictures, accessibility, the console, failed
//! requests and refusals of the page's own content policy.

use serde_json::Value;
use std::collections::BTreeSet;

use crate::browser::load::{Request, View};
use crate::gather::{PageSeen, Probe, Shot};
use crate::report::{Check, State};

/// The rules decided here, in the order of the report.
pub const RULES: [&str; 9] = [
    "cwbq.overflow",
    "cwbq.offscreen",
    "cwbq.empty",
    "cwbq.image",
    "cwbq.a11y",
    "cwbq.console",
    "cwbq.request",
    "cwbq.csp",
    "cwbq.placeholder",
];

/// Gathers findings; the same one on several screens becomes one that names them all.
#[derive(Default)]
pub struct Findings(Vec<(Check, Vec<String>)>);

impl Findings {
    pub fn add(&mut self, check: Check, screen: Option<View>) {
        let label = screen.map(|v| v.label());
        let same = |c: &Check| {
            (&c.id, &c.page, &c.seen, &c.place, c.state)
                == (
                    &check.id,
                    &check.page,
                    &check.seen,
                    &check.place,
                    check.state,
                )
        };
        match self.0.iter_mut().find(|(c, _)| same(c)) {
            Some((_, screens)) => {
                if let Some(l) = label
                    && !screens.contains(&l)
                {
                    screens.push(l);
                }
            }
            None => {
                let mut check = check;
                check.width = screen.map(|v| v.width);
                self.0.push((check, label.into_iter().collect()));
            }
        }
    }

    pub fn into_checks(self) -> Vec<Check> {
        self.0
            .into_iter()
            .map(|(mut c, screens)| {
                if screens.len() > 1 {
                    c.note = Some(format!("on the screens {}", screens.join(", ")));
                }
                c
            })
            .collect()
    }
}

/// An address as the report says it: paths of the folder without the local server.
fn shown(origin: &str, url: &str) -> String {
    url.strip_prefix(origin).unwrap_or(url).to_owned()
}

/// The host of a request that leaves this machine's server.
pub fn foreign_host(origin: &str, url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https" | "ws" | "wss") || url.starts_with(origin) {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    Some(host.rsplit('@').next()?.to_owned())
}

/// Why a request is a failed one. A refusal by the content policy is its own rule.
fn failure(r: &Request) -> Option<String> {
    if r.blocked_by_policy || r.url.starts_with("data:") {
        return None;
    }
    match (&r.failed, r.status) {
        (_, Some(s)) if s >= 400 => Some(format!("answered {s}")),
        (Some(e), _) => Some(e.clone()),
        _ => None,
    }
}

/// The browser asks for /favicon.ico on its own; a page that does not name one has no fault.
fn own_errand(origin: &str, r: &Request) -> bool {
    r.kind == "Other" && shown(origin, &r.url) == "/favicon.ico"
}

fn found(id: &str, page: &str, reason: &str, seen: impl Into<Value>) -> Check {
    let mut c = Check::failed(id, reason);
    c.page = Some(page.to_owned());
    c.seen = Some(seen.into());
    c
}

fn from_record(out: &mut Findings, origin: &str, page: &str, shot: &Shot) {
    for message in &shot.record.console {
        let message = message.replace(origin, "");
        let message: String = message.chars().take(200).collect();
        out.add(
            found("cwbq.console", page, "an error in the console", message),
            Some(shot.view),
        );
    }
    for request in &shot.record.requests {
        if own_errand(origin, request) {
            continue;
        }
        if let Some(why) = failure(request) {
            let mut c = found(
                "cwbq.request",
                page,
                "a request failed",
                shown(origin, &request.url),
            );
            c.place = Some(why);
            out.add(c, Some(shot.view));
        }
    }
    for v in &shot.record.violations {
        let blocked = shown(origin, &v.blocked);
        let mut c = found(
            "cwbq.csp",
            page,
            "the page's own content policy refuses this",
            format!("{}: {blocked}", v.directive),
        );
        if !v.source.is_empty() {
            c.place = Some(shown(origin, &v.source));
        }
        out.add(c, Some(shot.view));
    }
}

/// `narrow` is whether this screen is one the layout rules are asked for.
fn from_probe(out: &mut Findings, page: &str, shot: &Shot, probe: &Probe, layout: bool) {
    let at = Some(shot.view);
    if layout && probe.scroll_width > f64::from(shot.view.width) + 1.0 {
        let mut c = found(
            "cwbq.overflow",
            page,
            "the page is wider than the window",
            format!("{}px wide", probe.scroll_width),
        );
        c.wanted = Some(format!("at most {}px", shot.view.width).into());
        out.add(c, at);
    }
    let mut list = |id: &str, reason: &str, items: &[String]| {
        if let Some(first) = items.first() {
            let mut c = found(id, page, reason, first.clone());
            if items.len() > 1 {
                c.place = Some(format!(
                    "{} in all: {}",
                    items.len(),
                    items[..items.len().min(4)].join("; ")
                ));
            }
            out.add(c, at);
        }
    };
    if layout {
        list(
            "cwbq.offscreen",
            "elements reach outside the window",
            &probe.offscreen,
        );
    }
    list("cwbq.empty", "a section shows nothing", &probe.empty);
    list(
        "cwbq.image",
        "a picture does not load",
        &probe.broken_images,
    );
    for token in &probe.placeholders {
        out.add(
            found(
                "cwbq.placeholder",
                page,
                "a placeholder is left in the text",
                token.clone(),
            ),
            at,
        );
    }
    for v in probe.axe.iter().flatten() {
        let mut c = found(
            "cwbq.a11y",
            page,
            "axe-core finds a violation",
            format!("{} ({}): {}", v.id, v.impact, v.help),
        );
        c.place = Some(format!(
            "{} element(s), first {}: {}",
            v.count, v.first, v.why
        ));
        out.add(c, at);
    }
}

/// The findings of all pages, the rules that stayed unproven and why, and the foreign hosts.
pub fn faults(
    origin: &str,
    pages: &[PageSeen],
    layout_widths: &[u32],
    axe: &Result<(), String>,
) -> (Vec<Check>, BTreeSet<String>) {
    let mut out = Findings::default();
    let mut origins = BTreeSet::new();
    let mut not_seen: Vec<(String, String)> = Vec::new();
    let mut no_axe = axe.clone().err();
    for page in pages {
        for shot in &page.shots {
            from_record(&mut out, origin, &page.page, shot);
            for r in &shot.record.requests {
                if !r.blocked_by_policy
                    && let Some(host) = foreign_host(origin, &r.url)
                {
                    origins.insert(host);
                }
            }
            match &shot.probe {
                Ok(probe) => {
                    from_probe(
                        &mut out,
                        &page.page,
                        shot,
                        probe,
                        layout_widths.contains(&shot.view.width),
                    );
                    if probe.axe.is_none() && no_axe.is_none() {
                        no_axe = Some(format!(
                            "axe-core did not run: {}",
                            probe.axe_error.as_deref().unwrap_or("no result")
                        ));
                    }
                }
                Err(e) => {
                    let why = format!("{}: {e}", page.page);
                    if !not_seen.iter().any(|(p, _)| *p == page.page) {
                        not_seen.push((page.page.clone(), why));
                    }
                }
            }
        }
    }
    let mut checks = out.into_checks();
    for rule in RULES {
        let failed = checks.iter().any(|c| c.id == rule);
        let mut unproven: Vec<(Option<String>, String)> = not_seen
            .iter()
            .map(|(p, why)| (Some(p.clone()), why.clone()))
            .collect();
        let mut tool = "chromium";
        if rule == "cwbq.a11y"
            && let Some(why) = &no_axe
        {
            unproven = vec![(None, why.clone())];
            tool = "axe-core";
        }
        for (page, why) in &unproven {
            let mut c = Check::untooled(rule, tool, why.clone());
            c.page.clone_from(page);
            checks.push(c);
        }
        // The placeholder rule also reads the files; its pass is written with that.
        if !failed && unproven.is_empty() && rule != "cwbq.placeholder" {
            checks.push(Check::new(rule, State::Passed));
        }
    }
    (checks, origins)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foreign_host_is_told_from_the_local_server() {
        let own = "http://127.0.0.1:5000";
        assert_eq!(foreign_host(own, "http://127.0.0.1:5000/a.png"), None);
        assert_eq!(
            foreign_host(own, "https://u@cdn.example:8/a?b").as_deref(),
            Some("cdn.example:8")
        );
        assert_eq!(foreign_host(own, "data:text/plain,x"), None);
    }
}
