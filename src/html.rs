//! A page as a list of its elements and the text a visitor reads, taken from the file itself.
//!
//! This is what the checks use that need no browser: links, head data, placeholders. It is a
//! tokenizer, not a tree: what needs layout or the finished document is measured in the browser.

use html5gum::{DefaultEmitter, Token, Tokenizer};

#[derive(Debug, Clone)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// The raw content of `script`, `style` and `title`.
    pub text: String,
    pub in_head: bool,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Whether the `rel` attribute names this word.
    pub fn rel(&self, word: &str) -> bool {
        self.attr("rel")
            .is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case(word)))
    }
}

#[derive(Debug, Clone)]
pub struct Text {
    pub text: String,
    /// Inside `pre`, `code`, `kbd` or `samp`, where template braces are ordinary content.
    pub in_code: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Document {
    pub elements: Vec<Element>,
    /// The title, the text of the body and the texts in `alt`, `title` and `aria-label`.
    pub visible: Vec<Text>,
}

impl Document {
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements.iter().filter(move |e| e.name == name)
    }

    pub fn title(&self) -> Option<&str> {
        self.all("title")
            .map(|e| e.text.trim())
            .find(|t| !t.is_empty())
    }

    /// The content of `<meta name=…>` or `<meta property=…>`.
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.all("meta")
            .find(|e| {
                [e.attr("property"), e.attr("name")]
                    .iter()
                    .any(|a| a.is_some_and(|a| a.eq_ignore_ascii_case(key)))
            })
            .and_then(|e| e.attr("content"))
            .map(str::trim)
            .filter(|c| !c.is_empty())
    }
}

/// What may stand in a head. Any other element begins the body, whether or not the page writes
/// `</head>` or `<body>`, both of which HTML lets it leave out.
const HEAD: &[&str] = &[
    "html", "head", "title", "meta", "link", "script", "style", "base", "noscript", "template",
];

/// Elements that never have content, so they are not kept on the stack of open elements.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

pub fn parse(bytes: &[u8]) -> Document {
    let source = String::from_utf8_lossy(bytes);
    let mut emitter: DefaultEmitter = DefaultEmitter::default();
    // Without this the content of <script> would be read as markup.
    emitter.naively_switch_states(true);
    let mut doc = Document::default();
    // The open elements by name, with the index of the element in `doc.elements`.
    let mut open: Vec<(String, usize)> = Vec::new();
    let mut body = false;
    for token in Tokenizer::new_with_emitter(source.as_ref(), emitter) {
        let Ok(token) = token;
        match token {
            Token::StartTag(tag) => {
                let name = String::from_utf8_lossy(&tag.name).to_ascii_lowercase();
                let attrs: Vec<(String, String)> = tag
                    .attributes
                    .iter()
                    .map(|(k, v)| {
                        (
                            String::from_utf8_lossy(k).to_ascii_lowercase(),
                            String::from_utf8_lossy(v).into_owned(),
                        )
                    })
                    .collect();
                for (k, v) in &attrs {
                    if matches!(k.as_str(), "alt" | "title" | "aria-label") && !v.is_empty() {
                        doc.visible.push(Text {
                            text: v.clone(),
                            in_code: false,
                        });
                    }
                }
                // Inside <noscript> or <template> in the head an element does not end the head.
                let held = open.iter().any(|(n, _)| n == "noscript" || n == "template");
                if !body && !held && !HEAD.contains(&name.as_str()) {
                    body = true;
                    open.retain(|(n, _)| n != "head");
                }
                let in_head = !body;
                doc.elements.push(Element {
                    name: name.clone(),
                    attrs,
                    text: String::new(),
                    in_head,
                });
                if !VOID.contains(&name.as_str()) && !tag.self_closing {
                    open.push((name, doc.elements.len() - 1));
                }
            }
            Token::EndTag(tag) => {
                let name = String::from_utf8_lossy(&tag.name).to_ascii_lowercase();
                if let Some(at) = open.iter().rposition(|(n, _)| *n == name) {
                    open.truncate(at);
                }
            }
            Token::String(s) => {
                let text = String::from_utf8_lossy(&s).into_owned();
                if let Some((name, at)) = open.last()
                    && matches!(name.as_str(), "script" | "style" | "title")
                {
                    doc.elements[*at].text.push_str(&text);
                    if name == "title" {
                        doc.visible.push(Text {
                            text,
                            in_code: false,
                        });
                    }
                    continue;
                }
                let has = |names: &[&str]| open.iter().any(|(n, _)| names.contains(&n.as_str()));
                // Template and noscript content is not on the screen of a normal visitor.
                if has(&["head", "template", "noscript"]) || text.trim().is_empty() {
                    continue;
                }
                doc.visible.push(Text {
                    text,
                    in_code: has(&["pre", "code", "kbd", "samp"]),
                });
            }
            _ => {}
        }
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_content_is_not_markup_and_not_visible() {
        let d = parse(b"<head><title>T</title><script>var a = '<a href=x>';</script></head><body><p>hello <code>x</code></p><img alt='pic' src=a></body>");
        assert_eq!(d.all("a").count(), 0);
        assert_eq!(d.title(), Some("T"));
        let seen: Vec<&str> = d.visible.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(seen, ["T", "hello ", "x", "pic"]);
        assert!(d.visible[2].in_code && !d.visible[1].in_code);
    }
}
