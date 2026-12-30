//! What others read of the page: the card of a shared link and the views made for programs.

use serde_json::Value;

use super::{Found, Looked, Measured, texts, unreadable};
use crate::design::DesignCheck;
use crate::faults::local_path;
use crate::host::{Host, Resolved};
use crate::html::{self, Document};

/// Width and height of a PNG, GIF or JPEG, from its first bytes.
fn picture_size(b: &[u8]) -> Option<(u32, u32)> {
    let be = |at: usize, n: usize| {
        b.get(at..at + n)
            .map(|s| s.iter().fold(0u32, |a, x| a << 8 | u32::from(*x)))
    };
    if b.starts_with(b"\x89PNG") {
        return Some((be(16, 4)?, be(20, 4)?));
    }
    if b.starts_with(b"GIF8") {
        let le = |at: usize| Some(u32::from(*b.get(at)?) | u32::from(*b.get(at + 1)?) << 8);
        return Some((le(6)?, le(8)?));
    }
    if b.starts_with(&[0xff, 0xd8]) {
        let mut at = 2;
        while *b.get(at)? == 0xff {
            let marker = *b.get(at + 1)?;
            if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                return Some((be(at + 7, 2)?, be(at + 5, 2)?));
            }
            at += 2 + be(at + 2, 2)? as usize;
        }
    }
    None
}

fn host_of(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    rest.split(['/', '?', '#']).next()
}

/// What is missing of a share card of this profile.
fn card_faults(looked: &Looked<'_>, doc: &Document, profile: &str) -> (Vec<String>, Vec<String>) {
    let mut missing = Vec::new();
    let mut unknown = Vec::new();
    let mut need = |key: &str| {
        if doc.meta(key).is_none() {
            missing.push(format!("{key} is missing"));
        }
    };
    match profile {
        "large-card" => ["og:title", "og:description", "og:url", "og:image"]
            .iter()
            .for_each(|k| need(k)),
        "summary-only" => ["og:url", "og:image"].iter().for_each(|k| need(k)),
        "article-card" => ["og:url", "og:image"].iter().for_each(|k| need(k)),
        _ => need("description"),
    }
    let card = doc.meta("twitter:card");
    match profile {
        "large-card" => {
            if card != Some("summary_large_image") {
                missing.push("twitter:card is not summary_large_image".into());
            }
        }
        "summary-only" => {
            if card == Some("summary_large_image") {
                missing.push("twitter:card is summary_large_image".into());
            }
            if doc.title().is_none() && doc.meta("og:title").is_none() {
                missing.push("a title is missing".into());
            }
            if doc.meta("description").is_none() && doc.meta("og:description").is_none() {
                missing.push("a description is missing".into());
            }
        }
        "article-card" => {
            if doc.meta("og:type") != Some("article") {
                missing.push("og:type is not article".into());
            }
            if doc.meta("article:published_time").is_none() && doc.meta("article:author").is_none()
            {
                missing.push("article:published_time or article:author is missing".into());
            }
        }
        _ => {
            if doc.title().is_none() {
                missing.push("a title is missing".into());
            }
            if doc.meta("og:image").is_some() {
                missing.push("og:image is there, a minimal card has none".into());
            }
            return (missing, unknown);
        }
    }
    let Some(image) = doc.meta("og:image") else {
        return (missing, unknown);
    };
    if host_of(image).is_none() {
        missing.push("og:image must be a full address".into());
        return (missing, unknown);
    }
    // A picture on the page's own host must be in the folder.
    let own = doc.meta("og:url").and_then(host_of) == host_of(image);
    let file = image
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]))
        .and_then(|path| local_path("", path))
        .map(|p| Host::of(looked.folder).resolve(looked.folder, &p));
    if own && !matches!(file, Some(Resolved::File(_))) {
        missing.push(format!("{image} is not in the folder"));
    }
    if profile == "summary-only" {
        let meta = |k| doc.meta(k).and_then(|v: &str| v.parse::<u32>().ok());
        let size = meta("og:image:width")
            .zip(meta("og:image:height"))
            .or_else(|| match &file {
                Some(Resolved::File(f)) if own => picture_size(looked.folder.get(f)?),
                _ => None,
            });
        match size {
            Some((w, h)) if w != h => missing.push(format!("the picture is {w}x{h}, not square")),
            Some(_) => {}
            None => unknown.push("the size of the picture cannot be told".into()),
        }
    }
    (missing, unknown)
}

/// `cdsq.web.share-card`, from the head of each page.
pub fn share_card(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let profile = check.value.as_ref().and_then(Value::as_str).unwrap_or("");
    if !matches!(
        profile,
        "large-card" | "summary-only" | "article-card" | "minimal"
    ) {
        return unreadable(check);
    }
    looked
        .pages
        .iter()
        .map(|p| {
            let doc = html::parse(looked.folder.get(&p.page).unwrap_or_default());
            let (missing, unknown) = card_faults(looked, &doc, profile);
            let mut f = if !missing.is_empty() {
                Found::broken(
                    missing.join("; "),
                    format!("the page has no complete {profile}"),
                )
            } else if !unknown.is_empty() {
                Found::unread(unknown.join("; "))
            } else {
                Found::kept(profile)
            };
            f.page = Some(p.page.clone());
            f
        })
        .collect::<Vec<_>>()
        .into()
}

/// What the folder offers to programs: for each kind whether it is there and sound.
struct Views<'a> {
    looked: &'a Looked<'a>,
    docs: Vec<(String, Document)>,
}

impl Views<'_> {
    /// The files a `<link rel=alternate>` of this type names, and fixed names that are there.
    fn files(&self, types: &[&str], names: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for (page, doc) in &self.docs {
            for link in doc.all("link") {
                let fits =
                    link.rel("alternate") && link.attr("type").is_some_and(|t| types.contains(&t));
                if !fits {
                    continue;
                }
                let href = link.attr("href").unwrap_or_default();
                // The site's own full address counts by its path.
                let path = local_path(page, href).or_else(|| {
                    let (_, rest) = href.split_once("://")?;
                    rest.find('/').and_then(|at| local_path("", &rest[at..]))
                });
                if let Some(p) = path {
                    out.push(p.trim_start_matches('/').to_owned());
                }
            }
        }
        out.extend(
            names
                .iter()
                .filter(|n| self.looked.folder.get(n).is_some())
                .map(|n| (*n).to_owned()),
        );
        out.sort();
        out.dedup();
        out
    }

    fn xml(&self, files: &[String], roots: &[&str]) -> Result<String, String> {
        if files.is_empty() {
            return Err("it is not there".into());
        }
        for file in files {
            let Some(bytes) = self.looked.folder.get(file) else {
                return Err(format!("{file} is named but not in the folder"));
            };
            let text = String::from_utf8_lossy(bytes);
            let doc = roxmltree::Document::parse(&text)
                .map_err(|e| format!("{file} is not well-formed XML: {e}"))?;
            let root = doc.root_element().tag_name().name();
            if !roots.contains(&root) {
                return Err(format!("{file} starts with <{root}>"));
            }
        }
        Ok(files.join(" "))
    }

    fn feed(&self) -> Result<String, String> {
        let files = self.files(
            &["application/rss+xml", "application/atom+xml"],
            &["rss.xml", "feed.xml", "atom.xml"],
        );
        self.xml(&files, &["rss", "feed", "RDF"])
    }

    fn sitemap(&self) -> Result<String, String> {
        let mut files = self.files(&[], &["sitemap.xml", "sitemap-index.xml"]);
        let robots =
            String::from_utf8_lossy(self.looked.folder.get("robots.txt").unwrap_or_default());
        for line in robots.lines() {
            if let Some((key, url)) = line.split_once(':')
                && key.trim().eq_ignore_ascii_case("sitemap")
                && let Some((_, rest)) = url.trim().split_once("://")
                && let Some(at) = rest.find('/')
            {
                let name = rest[at + 1..].to_owned();
                if !files.contains(&name) {
                    files.push(name);
                }
            }
        }
        self.xml(&files, &["urlset", "sitemapindex"])
    }

    fn json_ld(&self) -> Result<String, String> {
        let mut count = 0;
        for (page, doc) in &self.docs {
            for script in doc.all("script") {
                if script.attr("type") != Some("application/ld+json") {
                    continue;
                }
                let value: Value = serde_json::from_str(&script.text)
                    .map_err(|e| format!("{page}: the block is not JSON: {e}"))?;
                let first = value.as_array().and_then(|a| a.first()).unwrap_or(&value);
                if first.get("@context").is_none() {
                    return Err(format!("{page}: the block has no @context"));
                }
                if !script.in_head {
                    return Err(format!("{page}: the block is not in <head>"));
                }
                count += 1;
            }
        }
        if count == 0 {
            return Err("it is not there".into());
        }
        Ok(format!("{count} blocks"))
    }

    fn llms(&self) -> Result<String, String> {
        match self.looked.folder.get("llms.txt") {
            None => Err("llms.txt is not there".into()),
            Some(b) if String::from_utf8_lossy(b).trim_start().starts_with("# ") => {
                Ok("llms.txt".into())
            }
            Some(_) => Err("llms.txt does not begin with a '# ' heading".into()),
        }
    }

    fn markdown(&self) -> Result<String, String> {
        for (page, _) in &self.docs {
            let stem = page.strip_suffix(".html").unwrap_or(page);
            let beside = format!("{stem}.md");
            let named: Vec<String> = self.files(&["text/markdown"], &[&beside]);
            if !named.iter().any(|f| self.looked.folder.get(f).is_some()) {
                return Err(format!("{page} has no Markdown twin ({beside})"));
            }
        }
        Ok("every page has one".into())
    }

    fn one(&self, kind: &str) -> Option<Result<String, String>> {
        Some(match kind {
            "rss-atom" => self.feed(),
            "sitemap" => self.sitemap(),
            "json-ld" => self.json_ld(),
            "llms-txt" => self.llms(),
            "markdown-twin" => self.markdown(),
            _ => return None,
        })
    }
}

/// `cdsq.web.machine-views`.
pub fn machine_views(check: &DesignCheck, looked: &Looked<'_>) -> Measured {
    let wanted = texts(check.value.as_ref());
    if wanted.is_empty() {
        return unreadable(check);
    }
    let views = Views {
        looked,
        docs: looked
            .pages
            .iter()
            .map(|p| {
                let doc = html::parse(looked.folder.get(&p.page).unwrap_or_default());
                (p.page.clone(), doc)
            })
            .collect(),
    };
    let mut out = Vec::new();
    for kind in &wanted {
        if kind == "none" {
            let there: Vec<&str> = ["rss-atom", "sitemap", "json-ld", "llms-txt"]
                .into_iter()
                .filter(|k| views.one(k).is_some_and(|r| r.is_ok()))
                .collect();
            out.push(Found::judge(
                there.is_empty(),
                if there.is_empty() {
                    "only HTML".to_owned()
                } else {
                    there.join(", ")
                },
                "the design wants HTML only",
            ));
            continue;
        }
        out.push(match views.one(kind) {
            Some(Ok(seen)) => Found::kept(format!("{kind}: {seen}")),
            Some(Err(why)) => {
                Found::broken(format!("{kind}: {why}"), format!("{kind} is not published"))
            }
            None => Found::unmeasured(format!("{kind} cannot be checked from a folder")),
        });
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_tells_its_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 0, 20, 0, 0, 0, 10]);
        assert_eq!(picture_size(&png), Some((20, 10)));
        assert_eq!(picture_size(b"GIF89a\x05\0\x07\0"), Some((5, 7)));
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 3, 0, 4,
        ];
        assert_eq!(picture_size(&jpeg), Some((4, 3)));
        assert_eq!(picture_size(b"text"), None);
    }
}
