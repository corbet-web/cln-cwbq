//! What the host that will serve the folder does with it: the `_headers` and `_redirects` files,
//! which file an address leads to, and the content type. The server and the link check both ask
//! here, so a link is judged by the same rules the browser is served by.
//!
//! The rules followed are those of Cloudflare's static assets: `/about` leads to `about.html`,
//! `/docs` to `/docs/` when there is a `docs/index.html`, redirects win over files.

use regex::Regex;

use crate::folder::Folder;

/// The two files the host reads and never serves.
const HIDDEN: [&str; 2] = ["_headers", "_redirects"];

#[derive(Debug, Clone)]
struct HeaderRule {
    pattern: Regex,
    set: Vec<(String, String)>,
    detach: Vec<String>,
}

#[derive(Debug, Clone)]
struct Redirect {
    pattern: Regex,
    to: String,
    status: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    File(String),
    Redirect(u16, String),
    NotFound,
}

#[derive(Debug, Clone)]
pub struct Host {
    headers: Vec<HeaderRule>,
    redirects: Vec<Redirect>,
}

/// `*` is any run of characters (named `splat`), `:name` one path segment.
fn pattern(source: &str) -> Option<Regex> {
    // A rule may name a host (`https://x.example/a`); only the path matters here.
    let path = match source.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |at| &rest[at..]),
        None => source,
    };
    let mut re = String::from("^");
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '*' {
            re.push_str("(?P<splat>.*)");
        } else if c == ':' && chars.peek().is_some_and(char::is_ascii_alphabetic) {
            let mut name = String::new();
            while let Some(n) = chars.next_if(|n| n.is_ascii_alphanumeric() || *n == '_') {
                name.push(n);
            }
            re.push_str(&format!("(?P<{name}>[^/]+)"));
        } else {
            re.push_str(&regex::escape(&c.to_string()));
        }
    }
    re.push('$');
    // A second splat would repeat a group name; such a rule matches nothing, as on the host.
    Regex::new(&re).ok()
}

fn parse_headers(text: &str) -> Vec<HeaderRule> {
    let mut rules: Vec<HeaderRule> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let body = line.trim();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            open = false;
            if let Some(p) = pattern(body) {
                rules.push(HeaderRule {
                    pattern: p,
                    set: vec![],
                    detach: vec![],
                });
                open = true;
            }
            continue;
        }
        let Some(rule) = rules.last_mut().filter(|_| open) else {
            continue;
        };
        if let Some(name) = body.strip_prefix('!') {
            rule.detach.push(name.trim().to_ascii_lowercase());
        } else if let Some((name, value)) = body.split_once(':') {
            rule.set
                .push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    rules
}

fn parse_redirects(text: &str) -> Vec<Redirect> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let from = words.next()?;
            let to = words.next()?;
            let status = words.next().and_then(|s| s.parse().ok()).unwrap_or(302);
            Some(Redirect {
                pattern: pattern(from)?,
                to: to.to_owned(),
                status,
            })
        })
        .collect()
}

/// `%41` to `A`; anything that is not a valid escape stays as it is.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn content_type(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "xml" => "application/xml",
        "rss" => "application/rss+xml",
        "atom" => "application/atom+xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "glb" => "model/gltf-binary",
        "md" => "text/markdown; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

impl Host {
    pub fn of(folder: &Folder) -> Self {
        let text = |name: &str| {
            folder
                .get(name)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default()
        };
        Self {
            headers: parse_headers(&text(HIDDEN[0])),
            redirects: parse_redirects(&text(HIDDEN[1])),
        }
    }

    /// The headers `_headers` gives this path, in the order of the file.
    pub fn headers_for(&self, path: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for rule in &self.headers {
            if rule.pattern.is_match(path) {
                out.retain(|(n, _)| !rule.detach.contains(&n.to_ascii_lowercase()));
                out.extend(rule.set.iter().cloned());
            }
        }
        out
    }

    /// Where a request path (percent-decoded, starting with `/`) leads.
    pub fn resolve(&self, folder: &Folder, path: &str) -> Resolved {
        for r in &self.redirects {
            if let Some(found) = r.pattern.captures(path) {
                let mut to = r.to.clone();
                for name in r.pattern.capture_names().flatten() {
                    let value = found.name(name).map_or("", |m| m.as_str());
                    to = to.replace(&format!(":{name}"), value);
                }
                // 200 is a rewrite: the target is served under the asked address.
                if r.status == 200 && to.starts_with('/') {
                    return self.file(folder, &to);
                }
                return Resolved::Redirect(r.status, to);
            }
        }
        self.file(folder, path)
    }

    fn file(&self, folder: &Folder, path: &str) -> Resolved {
        let rel = path.trim_start_matches('/');
        let have = |p: &str| !HIDDEN.contains(&p) && folder.get(p).is_some();
        if rel.is_empty() || rel.ends_with('/') {
            let index = format!("{rel}index.html");
            let page = rel.trim_end_matches('/');
            return if have(&index) {
                Resolved::File(index)
            } else if !page.is_empty() && have(&format!("{page}.html")) {
                Resolved::Redirect(307, format!("/{page}"))
            } else {
                Resolved::NotFound
            };
        }
        if have(rel) {
            Resolved::File(rel.to_owned())
        } else if have(&format!("{rel}.html")) {
            Resolved::File(format!("{rel}.html"))
        } else if have(&format!("{rel}/index.html")) {
            Resolved::Redirect(307, format!("/{rel}/"))
        } else {
            Resolved::NotFound
        }
    }

    /// The address a page is visited at. The host sends `/a.html` on to `/a`, and the rules of
    /// `_headers` are matched against the address a visitor ends up at.
    pub fn address(page: &str) -> String {
        match page.strip_suffix("index.html") {
            Some(dir) if dir.is_empty() || dir.ends_with('/') => format!("/{dir}"),
            _ => format!("/{}", page.strip_suffix(".html").unwrap_or(page)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_add_up_and_can_be_detached() {
        let rules = parse_headers(
            "/*\n  X-A: 1\n  X-B: 2\n# note\n/docs/*\n  ! X-A\n  X-B: 3\nhttps://h.example/:page.txt\n  X-C: 4\n",
        );
        let host = Host {
            headers: rules,
            redirects: vec![],
        };
        let names = |p: &str| {
            host.headers_for(p)
                .into_iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(names("/"), ["X-A=1", "X-B=2"]);
        assert_eq!(names("/docs/a"), ["X-B=2", "X-B=3"]);
        assert_eq!(names("/robots.txt"), ["X-A=1", "X-B=2", "X-C=4"]);
    }

    #[test]
    fn an_address_is_the_folder_for_an_index() {
        assert_eq!(Host::address("index.html"), "/");
        assert_eq!(Host::address("a/index.html"), "/a/");
        assert_eq!(Host::address("a/myindex.html"), "/a/myindex");
        assert_eq!(Host::address("b.htm"), "/b.htm");
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
    }
}
