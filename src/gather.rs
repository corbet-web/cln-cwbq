//! Every page in the browser, once for each screen a rule or a measure asks for: load it, keep
//! what the browser said, scroll through it, then measure it.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::browser::load::{Record, Tab, View};
use crate::browser::{Chromium, Launch};
use crate::host::Host;

const PROBE: &str = include_str!("probe.js");

/// The screen for a width: a phone, a tablet or a desk.
pub fn view(width: u32, dark: bool) -> View {
    let height = match width {
        0..=359 => 640,
        360..=389 => 800,
        390..=599 => 844,
        600..=1023 => 1024,
        _ => 800,
    };
    View {
        width,
        height,
        dark,
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AxeFinding {
    pub id: String,
    pub impact: String,
    pub help: String,
    pub count: u64,
    pub first: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Lines {
    pub median: f64,
    pub n: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Target {
    pub el: String,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Pair {
    pub fg: String,
    pub bg: String,
    pub el: String,
    /// A half-transparent fill is among what lies behind.
    pub washed: bool,
}

/// What `probe.js` returns.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Probe {
    pub scroll_width: f64,
    pub offscreen: Vec<String>,
    pub empty: Vec<String>,
    pub placeholders: Vec<String>,
    pub broken_images: Vec<String>,
    pub blank_alt: Vec<String>,
    pub failed_sheets: Vec<String>,
    pub overlaps: Vec<String>,
    pub clipped: Vec<String>,
    pub axe: Option<Vec<AxeFinding>>,
    pub axe_error: Option<String>,
    pub container: f64,
    pub has_main: bool,
    pub sections: Option<u64>,
    pub lines: Option<Lines>,
    /// Characters of the longest paragraph that stands on one line.
    pub longest_line: f64,
    /// Characters of the longest piece of running text outside any `<p>`.
    pub loose_prose: f64,
    /// Characters of all text on the screen, and of the running text among it.
    pub chars: u64,
    pub prose_chars: u64,
    /// Pictures that need a text alternative.
    pub images: u64,
    pub targets: Vec<Target>,
    pub ground: String,
    pub ink: Option<String>,
    /// In px: the size most of the running text has, that of `<body>` without any.
    pub text_size: f64,
    /// Readable text and disabled controls that `opacity` dims.
    pub dimmed: Vec<String>,
    pub colours: Vec<String>,
    pub pairs: Vec<Pair>,
    pub skipped_pairs: u64,
    /// Slot (`display`, `body`, `mono`) to the first family used, with one element using it.
    pub faces: BTreeMap<String, BTreeMap<String, String>>,
    /// The design's colours as the screen would show them, by check id.
    pub wanted: BTreeMap<String, Option<String>>,
    pub font_faces: u64,
    pub fonts_loaded: u64,
}

/// One page on one screen.
#[derive(Debug, Clone)]
pub struct Shot {
    pub view: View,
    /// What the browser said until the probe began; what the probe itself causes is not the page's.
    pub record: Record,
    /// How many of the requests were made before anything was scrolled.
    pub initial: usize,
    pub probe: Result<Probe, String>,
}

#[derive(Debug, Clone)]
pub struct PageSeen {
    pub page: String,
    pub shots: Vec<Shot>,
}

impl PageSeen {
    pub fn shot(&self, view: View) -> Option<&Shot> {
        self.shots.iter().find(|s| s.view == view)
    }
}

#[derive(Debug, Clone)]
pub struct Gather {
    pub launch: Launch,
    pub axe: Option<PathBuf>,
    /// The limit for one page on one screen.
    pub step: Duration,
    pub settle: Duration,
}

/// The browser, started when first needed and again after it hung or ended.
pub struct Session<'a> {
    how: &'a Launch,
    step: Duration,
    browser: Option<Chromium>,
    failures: u32,
}

impl<'a> Session<'a> {
    pub fn new(how: &'a Launch, step: Duration) -> Self {
        Self {
            how,
            step,
            browser: None,
            failures: 0,
        }
    }

    pub fn browser(&mut self) -> Result<&mut Chromium, String> {
        // A browser that fails again and again is not going to see the rest either.
        if self.failures >= 3 {
            return Err("the browser failed three times and was not started again".into());
        }
        if self.browser.is_none() {
            match Chromium::start(self.how, Instant::now() + self.step) {
                Ok(b) => self.browser = Some(b),
                Err(e) => {
                    self.failures = 3;
                    return Err(e);
                }
            }
        }
        self.browser.as_mut().ok_or_else(|| "no browser".to_owned())
    }

    /// A browser that just saw a page is in order; only failures in a row count.
    pub fn worked(&mut self) {
        self.failures = 0;
    }

    /// After a failed step the browser is ended with its children; the next step gets a new one.
    pub fn discard(&mut self) {
        self.browser = None;
        self.failures += 1;
    }
}

struct Script {
    axe: Option<String>,
    probe: String,
}

fn measure(
    browser: &mut Chromium,
    how: &Gather,
    url: &str,
    view: View,
    script: &Script,
) -> Result<Shot, String> {
    let mut tab = Tab::open(browser, url, view, how.settle, how.step)?;
    let initial = tab.record.requests.len();
    tab.scroll_through()?;
    let record = tab.record.clone();
    if let Some(axe) = &script.axe {
        tab.eval(&format!("{axe}\n;true"))?;
    }
    let value = tab.eval(&script.probe)?;
    let probe = serde_json::from_value(value).map_err(|e| format!("the probe's answer: {e}"));
    Ok(Shot {
        view,
        record,
        initial,
        probe,
    })
}

impl Gather {
    /// The axe-core source, or why accessibility stays unproven.
    pub fn axe_source(&self) -> Result<String, String> {
        let path = self
            .axe
            .as_ref()
            .ok_or("axe-core is not available: CWBQ_AXE names its axe.min.js")?;
        match std::fs::read_to_string(path) {
            Ok(s) if s.contains("axe") => Ok(s),
            Ok(_) => Err(format!("{} is not axe-core", path.display())),
            Err(e) => Err(format!("axe-core: {}: {e}", path.display())),
        }
    }

    /// Looks at every page on every screen. `options` is handed to the probe.
    pub fn pages(
        &self,
        origin: &str,
        pages: &[&str],
        views: &[View],
        options: &serde_json::Value,
    ) -> Vec<PageSeen> {
        let script = Script {
            axe: self.axe_source().ok(),
            probe: format!("({PROBE})({options})"),
        };
        let mut session = Session::new(&self.launch, self.step);
        pages
            .iter()
            .map(|page| {
                let url = url_of(origin, page);
                let mut broken: Option<String> = None;
                let shots = views
                    .iter()
                    .map(|&view| {
                        let result = match &broken {
                            // A page that hangs on one screen is not tried on all the others.
                            Some(e) => Err(e.clone()),
                            None => session
                                .browser()
                                .and_then(|browser| measure(browser, self, &url, view, &script))
                                .inspect(|_| session.worked()),
                        };
                        result.unwrap_or_else(|e| {
                            if broken.is_none() {
                                broken = Some(e.clone());
                                session.discard();
                            }
                            Shot {
                                view,
                                record: Record::default(),
                                initial: 0,
                                probe: Err(e),
                            }
                        })
                    })
                    .collect();
                PageSeen {
                    page: (*page).to_owned(),
                    shots,
                }
            })
            .collect()
    }
}

/// The address of a page on the local server. A file name may hold characters an address cannot.
pub fn url_of(origin: &str, page: &str) -> String {
    let path: String = Host::address(page)
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("{origin}{path}")
}
