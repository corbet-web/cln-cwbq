//! For what a program cannot see: pictures of every page and the questions of the design, to be
//! answered by somebody who did not build the page.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

use crate::browser::load::{Tab, View};
use crate::check::{Options, designed, for_eyes, measured, observe, outside, question_of};
use crate::design::Design;
use crate::folder::Folder;
use crate::gather::{Session, url_of, view};
use crate::measures::Looked;
use crate::problem::Problem;
use crate::report::{CONTRACT, Who};
use crate::server::Server;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub who: Who,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub wanted: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub unit: Option<String>,
    /// Yes means the design is kept.
    pub ask: String,
    pub how: String,
    pub pictures: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Questions {
    pub contract: u32,
    pub digest: String,
    /// Names the checks of the design file; the answers carry it back.
    pub design: String,
    pub questions: Vec<Question>,
}

/// The screens of the pictures.
const SCREENS: [(&str, u32); 2] = [("desktop", 1280), ("phone", 390)];

struct Picture {
    name: String,
    page: String,
    first: bool,
}

/// `docs/a.html` to `docs__a`.
fn slug(page: &str) -> String {
    page.trim_end_matches(".html")
        .trim_end_matches(".htm")
        .replace('/', "__")
}

fn which(field: &str, pictures: &[Picture], pages: Option<&[String]>) -> Vec<String> {
    let opening = field.starts_with("hero-") || field == "fold-peek";
    let whole = field == "whole" || field.starts_with("footer-") || field.starts_with("section-");
    pictures
        .iter()
        .filter(|p| pages.is_none_or(|of| of.contains(&p.page)))
        .filter(|p| !(opening && !p.first) && !(whole && p.first))
        .map(|p| p.name.clone())
        .collect()
}

fn shoot(
    session: &mut Session<'_>,
    options: &Options,
    url: &str,
    at: View,
) -> Result<[Vec<u8>; 2], String> {
    let browser = session.browser()?;
    let mut tab = Tab::open(browser, url, at, options.gather.settle, options.gather.step)?;
    tab.scroll_through()?;
    Ok([tab.screenshot(false)?, tab.screenshot(true)?])
}

/// Writes the pictures and `questions.json` into `out`.
pub fn look(
    dir: &Path,
    design: &Design,
    out: &Path,
    options: &Options,
) -> Result<Questions, Problem> {
    let fail = |detail: String| Problem::new("look", "The pictures could not be made", detail);
    outside(dir, out)?;
    let folder = Arc::new(Folder::read(dir)?);
    let digest = folder.digest();
    let pages = folder.pages();
    if pages.is_empty() {
        return Err(fail("the folder holds no .html page".into()));
    }
    std::fs::create_dir_all(out).map_err(|e| fail(format!("{}: {e}", out.display())))?;
    let server = Server::start(folder.clone())?;
    let mut session = Session::new(&options.gather.launch, options.gather.step);
    let mut pictures = Vec::new();
    for page in pages {
        let url = url_of(&server.origin(), page);
        for (screen, width) in SCREENS {
            for &dark in &options.schemes {
                let scheme = if dark { "dark" } else { "light" };
                let shots = shoot(&mut session, options, &url, view(width, dark))
                    .map_err(|e| fail(format!("{page} on the {screen} in {scheme}: {e}")))?;
                for (bytes, part) in shots.iter().zip(["first", "whole"]) {
                    let name = format!("{}-{screen}-{scheme}-{part}.png", slug(page));
                    std::fs::write(out.join(&name), bytes).map_err(|e| fail(e.to_string()))?;
                    pictures.push(Picture {
                        name,
                        page: page.to_string(),
                        first: part == "first",
                    });
                }
            }
        }
    }
    // The checks of code that the program cannot read on some page are questions too.
    let seen = observe(
        &server.origin(),
        folder.pages().as_slice(),
        Some(design),
        options,
    );
    let designed = designed(&seen);
    let looked = Looked {
        folder: &folder,
        design,
        pages: &designed,
        origin: &server.origin(),
    };
    let mut questions = Vec::new();
    for c in &design.checks {
        let unread = match c.who {
            Who::Code => match for_eyes(&measured(c, &looked)) {
                Some(pages) => Some(pages),
                None => continue,
            },
            _ => None,
        };
        let mut shown = which(&c.field, &pictures, unread.as_deref());
        // A field of the first screen or the footer narrows the pictures; never to none.
        if shown.is_empty() {
            shown = which("", &pictures, unread.as_deref());
        }
        questions.push(Question {
            id: c.id.clone(),
            who: if c.who == Who::Code {
                Who::Model
            } else {
                c.who
            },
            wanted: c.wanted(),
            unit: c.unit.clone(),
            ask: question_of(c),
            how: c.how.clone(),
            pictures: shown,
        });
    }
    let questions = Questions {
        contract: CONTRACT,
        digest,
        design: design.digest(),
        questions,
    };
    let text = serde_json::to_string_pretty(&questions).map_err(|e| fail(e.to_string()))?;
    std::fs::write(out.join("questions.json"), text + "\n").map_err(|e| fail(e.to_string()))?;
    Ok(questions)
}
