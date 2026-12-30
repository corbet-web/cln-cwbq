//! The faults that need no browser: placeholders left in the text, and links and files that
//! point at nothing.

use regex::Regex;
use serde_json::Value;

use crate::folder::Folder;
use crate::host::{Host, Resolved, percent_decode};
use crate::html::{self, Document};
use crate::report::Check;

/// A case that matters: `TODO` is a mark, "todo" is a Spanish word; "Lorem" begins most filler.
fn placeholder_pattern() -> Option<Regex> {
    Regex::new(r"\{\{|\}\}|\{%|\bTODO\b|(?i:\blorem\b)|\bundefined\b|\bNaN\b").ok()
}

pub fn placeholders(page: &str, doc: &Document) -> Vec<Check> {
    let Some(re) = placeholder_pattern() else {
        return vec![Check::unproven("cwbq.placeholder", "the pattern is faulty")];
    };
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for text in &doc.visible {
        for m in re.find_iter(&text.text) {
            let braces = m.as_str().starts_with(['{', '}']);
            // Template braces are ordinary content of a code sample.
            if (braces && text.in_code) || seen.contains(&m.as_str()) {
                continue;
            }
            seen.push(m.as_str());
            let mut c = Check::failed("cwbq.placeholder", "a placeholder is left in the text");
            c.page = Some(page.to_owned());
            c.seen = Some(Value::from(m.as_str()));
            c.place = Some(text.text.trim().chars().take(80).collect());
            out.push(c);
        }
    }
    out
}

/// The addresses a `srcset` lists. A comma ends an entry only after its address, so that a
/// `data:` address with commas stays whole.
fn srcset(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = value;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return out;
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let url = &rest[..end];
        rest = &rest[end..];
        if url.ends_with(',') {
            out.push(url.trim_end_matches(','));
            continue;
        }
        out.push(url);
        // Skip the descriptor up to the next comma.
        rest = rest.find(',').map_or("", |at| &rest[at..]);
    }
}

fn css_addresses(css: &str) -> Vec<String> {
    let (Ok(comment), Ok(re)) = (
        Regex::new(r"(?s)/\*.*?\*/"),
        Regex::new(
            r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)"'\s]+))\s*\)|@import\s+(?:"([^"]*)"|'([^']*)')"#,
        ),
    ) else {
        return Vec::new();
    };
    let css = comment.replace_all(css, " ");
    re.captures_iter(&css)
        .filter_map(|c| {
            (1..=5)
                .find_map(|i| c.get(i))
                .map(|m| m.as_str().to_owned())
        })
        .collect()
}

/// The path in the folder a reference in the file at `from` asks for, or `None` when it leaves
/// the site (another host, `mailto:`, `data:`) or stays on the page (`#part`).
pub fn local_path(from: &str, reference: &str) -> Option<String> {
    let r = reference.trim();
    if r.is_empty() || r.starts_with('#') || r.starts_with("//") {
        return None;
    }
    let path = r.split(['?', '#']).next().unwrap_or_default();
    // A colon before the first slash is a scheme.
    if path.split('/').next().unwrap_or_default().contains(':') {
        return None;
    }
    let path = percent_decode(path);
    let dir = from.rsplit_once('/').map_or("", |(d, _)| d);
    let joined = if path.starts_with('/') {
        path.clone()
    } else if path.is_empty() {
        format!("/{from}")
    } else {
        format!("/{dir}/{path}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let slash = joined.ends_with('/') || joined.ends_with("/.") || joined.ends_with("/..");
    let mut out = format!("/{}", parts.join("/"));
    if slash && !parts.is_empty() {
        out.push('/');
    }
    Some(out)
}

fn leads_somewhere(host: &Host, folder: &Folder, served: &[String], path: &str) -> bool {
    let mut path = path.to_owned();
    for _ in 0..5 {
        // What the host answers itself needs no file. Asked at every step, so that a redirect
        // to such a path is kept too.
        if served.contains(&path) {
            return true;
        }
        match host.resolve(folder, &path) {
            Resolved::File(_) => return true,
            Resolved::NotFound => return false,
            Resolved::Redirect(_, to) => {
                let Some(next) = local_path("", &to) else {
                    return true; // another host
                };
                path = next;
            }
        }
    }
    false
}

/// The references of a page: what an element names and what its styles load.
fn references(doc: &Document) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in &doc.elements {
        let names: &[&str] = match e.name.as_str() {
            "a" | "area" | "image" | "use" => &["href", "xlink:href"],
            // A preconnect names a host, not a file.
            "link" if e.rel("preconnect") || e.rel("dns-prefetch") || e.rel("canonical") => &[],
            "link" => &["href", "imagesrcset"],
            "script" | "iframe" | "embed" | "audio" | "track" | "input" => &["src"],
            "img" | "source" => &["src", "srcset"],
            "video" => &["src", "poster"],
            "object" => &["data"],
            _ => &[],
        };
        for name in names {
            let Some(value) = e.attr(name) else { continue };
            let urls = if name.ends_with("srcset") {
                srcset(value)
            } else {
                vec![value]
            };
            for url in urls {
                out.push((format!("<{} {name}>", e.name), url.to_owned()));
            }
        }
        if let Some(style) = e.attr("style") {
            for url in css_addresses(style) {
                out.push((format!("<{} style>", e.name), url));
            }
        }
        if e.name == "style" {
            for url in css_addresses(&e.text) {
                out.push(("<style>".into(), url));
            }
        }
    }
    out
}

/// Links and files of all pages and style sheets that lead nowhere. A path of `served` is one the
/// host answers itself.
pub fn links(folder: &Folder, served: &[String]) -> Vec<Check> {
    let host = Host::of(folder);
    let mut out = Vec::new();
    let mut judge = |file: &str, base: &str, what: &str, url: &str| {
        let Some(path) = local_path(base, url) else {
            return;
        };
        if !leads_somewhere(&host, folder, served, &path) {
            let mut c = Check::failed("cwbq.link", "it points at nothing in the folder");
            c.page = Some(file.to_owned());
            c.seen = Some(Value::from(url));
            c.place = Some(what.to_owned());
            if !out.contains(&c) {
                out.push(c);
            }
        }
    };
    for page in folder.pages() {
        let doc = html::parse(folder.get(page).unwrap_or_default());
        // A <base> moves what relative references are relative to; one on another host takes
        // them out of the folder.
        let base = doc.all("base").find_map(|b| b.attr("href"));
        let from = match base {
            None => Some(page.to_owned()),
            Some(b) => local_path(page, b).map(|p| {
                let p = p.trim_start_matches('/');
                if p.is_empty() || p.ends_with('/') {
                    format!("{p}index.html")
                } else {
                    p.to_owned()
                }
            }),
        };
        let Some(from) = from else { continue };
        for (what, url) in references(&doc) {
            judge(page, &from, &what, &url);
        }
    }
    for sheet in folder.paths().filter(|p| p.ends_with(".css")) {
        let text = String::from_utf8_lossy(folder.get(sheet).unwrap_or_default());
        for url in css_addresses(&text) {
            judge(sheet, sheet, "style sheet", &url);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_is_turned_into_the_path_it_asks_for() {
        let at = |r| local_path("docs/a/page.html", r);
        assert_eq!(at("b.png").as_deref(), Some("/docs/a/b.png"));
        assert_eq!(at("../b%20c.png?x=1#y").as_deref(), Some("/docs/b c.png"));
        assert_eq!(at("/x/").as_deref(), Some("/x/"));
        assert_eq!(at("../../../..").as_deref(), Some("/"));
        assert_eq!(at("?q").as_deref(), Some("/docs/a/page.html"));
        for away in [
            "https://x.example/",
            "//x.example/a",
            "mailto:a@b",
            "#top",
            "",
            "data:,x",
        ] {
            assert_eq!(at(away), None, "{away}");
        }
    }

    #[test]
    fn a_srcset_names_each_address() {
        assert_eq!(
            srcset("a.png 1x, b.png 2x,c.png, data:image/png;base64,AA== 3x"),
            ["a.png", "b.png", "c.png", "data:image/png;base64,AA=="]
        );
        assert_eq!(
            css_addresses(
                "/* url(no.png) */ @import 'i.css'; a{b:url( \"x y.png\" )} c{d:url(z.woff2)}"
            ),
            ["i.css", "x y.png", "z.woff2"]
        );
    }
}
