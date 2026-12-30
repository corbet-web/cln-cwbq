//! What it costs to deliver the page: the weight of the first load and where fonts come from.

use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Write;

use super::{DESK, Found, Looked, Measured, number, on_view, unreadable};
use crate::design::DesignCheck;
use crate::gather::{Shot, view};
use crate::host::{Host, Resolved, content_type};
use crate::rendered::foreign_host;

/// Text is compressed by the host, pictures and woff2 already are.
fn compressible(kind: &str) -> bool {
    kind.starts_with("text/")
        || kind.contains("json")
        || kind.contains("xml")
        || matches!(kind, "font/ttf" | "font/otf" | "application/wasm")
}

/// Brotli at quality 4, what a CDN typically applies on the fly.
fn compressed(bytes: &[u8]) -> Option<usize> {
    let mut out = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 4, 22);
        w.write_all(bytes).ok()?;
    }
    Some(out.len())
}

/// The bytes of the requests made before anything was scrolled.
fn weight(looked: &Looked<'_>, shot: &Shot) -> Result<(u64, usize), String> {
    let host = Host::of(looked.folder);
    let mut asked = BTreeSet::new();
    let mut total = 0u64;
    for r in shot.record.requests.iter().take(shot.initial) {
        if r.blocked_by_policy || r.url.starts_with("data:") || !asked.insert(r.url.clone()) {
            continue;
        }
        if foreign_host(looked.origin, &r.url).is_some() {
            if r.failed.is_some() || r.encoded == 0 {
                return Err(format!(
                    "{} could not be fetched, so its size is unknown",
                    r.url
                ));
            }
            total += r.encoded;
            continue;
        }
        let Some(path) = r.url.strip_prefix(looked.origin) else {
            continue;
        };
        let path = crate::host::percent_decode(path.split(['?', '#']).next().unwrap_or(""));
        if let Resolved::File(f) = host.resolve(looked.folder, &path) {
            let bytes = looked.folder.get(&f).unwrap_or_default();
            total += if compressible(content_type(&f)) {
                compressed(bytes).ok_or("compression failed")? as u64
            } else {
                bytes.len() as u64
            };
        }
    }
    Ok((total, asked.len()))
}

/// `cdsq.web.weight-budget`: KB of 1000 bytes.
pub fn transfer_kb(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let Some(budget) = number(check.value.as_ref()) else {
        return unreadable(check);
    };
    let found = on_view(looked, view(DESK, false), |_, shot, _| {
        match weight(looked, shot) {
            Ok((bytes, requests)) => {
                let kb = (bytes as f64 / 100.0).round() / 10.0;
                Found::judge(
                    kb <= budget,
                    format!("{kb} KB in {requests} requests"),
                    format!("the first load is heavier than {budget} KB"),
                )
            }
            Err(e) => Found::open(e),
        }
    });
    Measured {
        found,
        note: Some("first load without scrolling, 1280px, empty cache: bodies of the folder's files, text compressed with brotli quality 4, other files as they are, without headers; foreign hosts as received".into()),
    }
}

/// `cdsq.web.font-loading`.
pub fn font_loading(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let wanted = check.value.as_ref().and_then(Value::as_str).unwrap_or("");
    if !matches!(wanted, "system-only" | "self-hosted" | "external-cdn") {
        return unreadable(check);
    }
    on_view(looked, view(DESK, false), |_, shot, probe| {
        let requests = &shot.record.requests;
        let fonts = requests.iter().filter(|r| r.kind == "Font").count();
        let foreign: Vec<&str> = requests
            .iter()
            .filter(|r| foreign_host(looked.origin, &r.url).is_some())
            .filter(|r| {
                // A foreign style sheet is a font style sheet when its address says so.
                let url = r.url.to_ascii_lowercase();
                r.kind == "Font"
                    || (r.kind == "Stylesheet" && (url.contains("font") || url.contains("typekit")))
            })
            .map(|r| r.url.as_str())
            .collect();
        let seen = format!(
            "{} @font-face rules, {} loaded, {fonts} font requests, foreign: {}",
            probe.font_faces,
            probe.fonts_loaded,
            if foreign.is_empty() {
                "none".into()
            } else {
                foreign.join(" ")
            }
        );
        let good = match wanted {
            "system-only" => probe.font_faces == 0 && fonts == 0 && foreign.is_empty(),
            "self-hosted" => probe.fonts_loaded >= 1 && foreign.is_empty(),
            _ => !foreign.is_empty(),
        };
        Found::judge(good, seen, format!("the fonts are not {wanted}"))
    })
    .into()
}
