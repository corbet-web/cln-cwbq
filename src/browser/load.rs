//! One load of one page in a fresh browser context, and what the browser said while doing it:
//! console errors, refusals of the page's content policy, and every request.

use base64::Engine;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use super::Chromium;

/// The screen a page is loaded for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub width: u32,
    pub height: u32,
    pub dark: bool,
}

impl View {
    pub fn label(&self) -> String {
        format!(
            "{} {}",
            self.width,
            if self.dark { "dark" } else { "light" }
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    id: String,
    pub url: String,
    /// The browser's resource type: Document, Stylesheet, Script, Image, Font, Media, Fetch, …
    pub kind: String,
    pub status: Option<u16>,
    pub failed: Option<String>,
    /// Refused by the content policy, so it was never sent.
    pub blocked_by_policy: bool,
    /// Bytes on the wire, headers included; meaningful for foreign hosts.
    pub encoded: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub directive: String,
    pub blocked: String,
    pub source: String,
}

#[derive(Debug, Clone, Default)]
pub struct Record {
    pub console: Vec<String>,
    pub violations: Vec<Violation>,
    pub requests: Vec<Request>,
}

/// Runs in a world of its own, which the page's scripts can neither see nor change.
const LISTEN: &str = "document.addEventListener('securitypolicyviolation', (e) => { if (e.disposition === 'enforce') cwbqViolation(JSON.stringify([e.effectiveDirective || e.violatedDirective, e.blockedURI, e.sourceFile ? e.sourceFile + ':' + e.lineNumber : ''])); }, true);";

/// Entrance animations are brought to their end and endless ones removed, so that layout and
/// contrast are measured at rest. No style is injected: the page's policy would refuse it.
pub const AT_REST: &str = "document.getAnimations().forEach((a) => { try { const t = a.effect && a.effect.getComputedTiming(); if (t && t.endTime === Infinity) a.cancel(); else a.finish(); } catch (e) {} }); true";

/// Walks down the page and back, so that lazy pictures load and scroll effects have happened.
const SCROLL: &str = "(async () => { const step = Math.max(innerHeight, 200); for (let y = 0, i = 0; i < 80 && y < document.documentElement.scrollHeight; y += step, i++) { scrollTo({ top: y, behavior: 'instant' }); await new Promise((r) => setTimeout(r, 40)); } scrollTo({ top: 0, behavior: 'instant' }); return true; })()";

pub struct Tab<'a> {
    browser: &'a mut Chromium,
    context: String,
    session: String,
    deadline: Instant,
    settle: Duration,
    view: View,
    pub record: Record,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or_default().to_owned()
}

impl<'a> Tab<'a> {
    /// Loads `url` and waits for load, fonts and the settling time.
    ///
    /// The page's content policy stays in force, so the page is the one a visitor gets. Looking
    /// into it afterwards needs no exception: the DevTools protocol evaluates scripts whatever
    /// the policy says.
    pub fn open(
        browser: &'a mut Chromium,
        url: &str,
        view: View,
        settle: Duration,
        step: Duration,
    ) -> Result<Self, String> {
        let deadline = Instant::now() + step;
        browser.events.clear();
        let context = text(
            &browser.call(None, "Target.createBrowserContext", json!({}), deadline)?["browserContextId"],
        );
        let target = browser.call(
            None,
            "Target.createTarget",
            json!({ "url": "about:blank", "browserContextId": context }),
            deadline,
        )?;
        let attached = browser.call(
            None,
            "Target.attachToTarget",
            json!({ "targetId": target["targetId"], "flatten": true }),
            deadline,
        )?;
        let mut tab = Self {
            session: text(&attached["sessionId"]),
            browser,
            context,
            deadline,
            settle,
            view,
            record: Record::default(),
        };
        for domain in ["Page", "Runtime", "Network", "Log"] {
            tab.call(&format!("{domain}.enable"), json!({}))?;
        }
        tab.call("Network.setCacheDisabled", json!({ "cacheDisabled": true }))?;
        // A phone honours the viewport tag; a page without one is laid out wide there, as online.
        tab.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": view.width, "height": view.height, "deviceScaleFactor": 1, "mobile": view.width < 600 }),
        )?;
        tab.call(
            "Emulation.setEmulatedMedia",
            json!({ "features": [{ "name": "prefers-color-scheme", "value": if view.dark { "dark" } else { "light" } }] }),
        )?;
        tab.call(
            "Runtime.addBinding",
            json!({ "name": "cwbqViolation", "executionContextName": "cwbq" }),
        )?;
        tab.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": LISTEN, "worldName": "cwbq" }),
        )?;
        let went = tab.call("Page.navigate", json!({ "url": url }))?;
        if let Some(e) = went["errorText"].as_str() {
            return Err(format!("the page did not load: {e}"));
        }
        tab.browser
            .wait_for(&tab.session, "Page.loadEventFired", deadline)?;
        tab.eval("document.fonts.ready.then(() => true)")?;
        tab.browser.pump(settle)?;
        tab.collect();
        Ok(tab)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.browser
            .call(Some(&self.session), method, params, self.deadline)
    }

    /// Evaluates a script (promises are awaited) and returns its value.
    pub fn eval(&mut self, script: &str) -> Result<Value, String> {
        let r = self.call(
            "Runtime.evaluate",
            json!({ "expression": script, "awaitPromise": true, "returnByValue": true }),
        )?;
        if let Some(e) = r.get("exceptionDetails") {
            let what = e["exception"]["description"]
                .as_str()
                .or(e["text"].as_str())
                .unwrap_or("unknown");
            return Err(format!("a script failed: {}", first_line(what)));
        }
        Ok(r["result"]["value"].clone())
    }

    /// Scrolls through the page, lets it settle again and brings animations to rest.
    pub fn scroll_through(&mut self) -> Result<(), String> {
        self.eval(SCROLL)?;
        self.browser.pump(self.settle)?;
        self.eval(AT_REST)?;
        self.collect();
        Ok(())
    }

    /// A PNG of the first screen, or of the whole page (up to 16000 px).
    pub fn screenshot(&mut self, whole: bool) -> Result<Vec<u8>, String> {
        let mut params = json!({ "format": "png" });
        if whole {
            let m = self.call("Page.getLayoutMetrics", json!({}))?;
            let height = m["cssContentSize"]["height"]
                .as_f64()
                .unwrap_or(f64::from(self.view.height))
                .clamp(1.0, 16000.0);
            params["captureBeyondViewport"] = json!(true);
            params["clip"] =
                json!({ "x": 0, "y": 0, "width": self.view.width, "height": height, "scale": 1 });
        }
        let shot = self.call("Page.captureScreenshot", params)?;
        base64::engine::general_purpose::STANDARD
            .decode(shot["data"].as_str().unwrap_or_default())
            .map_err(|e| format!("the picture was not readable: {e}"))
    }

    /// Moves what the browser has said so far into the record.
    pub fn collect(&mut self) {
        for event in std::mem::take(&mut self.browser.events) {
            if event["sessionId"] != self.session.as_str() {
                continue;
            }
            let p = &event["params"];
            let id = text(&p["requestId"]);
            let request = |r: &mut Record| r.requests.iter().rposition(|q| q.id == id);
            match event["method"].as_str().unwrap_or_default() {
                "Network.requestWillBeSent" => {
                    if let Some(at) = request(&mut self.record)
                        && let Some(status) = p["redirectResponse"]["status"].as_u64()
                    {
                        self.record.requests[at].status = u16::try_from(status).ok();
                    }
                    self.record.requests.push(Request {
                        id,
                        url: text(&p["request"]["url"]),
                        kind: text(&p["type"]),
                        ..Request::default()
                    });
                }
                "Network.responseReceived" => {
                    if let Some(at) = request(&mut self.record) {
                        let q = &mut self.record.requests[at];
                        q.status = p["response"]["status"]
                            .as_u64()
                            .and_then(|s| u16::try_from(s).ok());
                        q.kind = text(&p["type"]);
                    }
                }
                "Network.loadingFinished" => {
                    if let Some(at) = request(&mut self.record) {
                        self.record.requests[at].encoded =
                            p["encodedDataLength"].as_f64().unwrap_or(0.0) as u64;
                    }
                }
                "Network.loadingFailed" => {
                    if let Some(at) = request(&mut self.record) {
                        let q = &mut self.record.requests[at];
                        q.blocked_by_policy = p["blockedReason"] == "csp";
                        // A request the page itself gave up (a video range, a navigation) is no fault.
                        if p["canceled"] != true {
                            q.failed = Some(text(&p["errorText"]));
                        }
                    }
                }
                "Network.webSocketCreated" => self.record.requests.push(Request {
                    id,
                    url: text(&p["url"]),
                    kind: "WebSocket".into(),
                    ..Request::default()
                }),
                "Runtime.consoleAPICalled" => {
                    if p["type"] == "error" || p["type"] == "assert" {
                        let words: Vec<String> = p["args"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|a| match (&a["value"], a["description"].as_str()) {
                                (Value::String(s), _) => s.clone(),
                                (Value::Null, Some(d)) => first_line(d),
                                (v, _) => v.to_string(),
                            })
                            .collect();
                        self.record.console.push(words.join(" "));
                    }
                }
                "Runtime.exceptionThrown" => {
                    let e = &p["exceptionDetails"];
                    let what = e["exception"]["description"]
                        .as_str()
                        .or(e["text"].as_str())
                        .unwrap_or("an uncaught error");
                    self.record.console.push(first_line(what));
                }
                "Log.entryAdded" => {
                    let e = &p["entry"];
                    let words = text(&e["text"]);
                    // Failed requests and policy refusals are reported under their own rules.
                    if e["level"] == "error"
                        && e["source"] != "network"
                        && !words.contains("Content Security Policy")
                    {
                        self.record.console.push(words);
                    }
                }
                "Runtime.bindingCalled" if p["name"] == "cwbqViolation" => {
                    if let Ok([directive, blocked, source]) = serde_json::from_str::<[String; 3]>(
                        p["payload"].as_str().unwrap_or_default(),
                    ) {
                        self.record.violations.push(Violation {
                            directive,
                            blocked,
                            source,
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

impl Drop for Tab<'_> {
    fn drop(&mut self) {
        // A context left open keeps its page running and using the processor.
        let soon = Instant::now() + Duration::from_secs(2);
        let _ = self.browser.call(
            None,
            "Target.disposeBrowserContext",
            json!({ "browserContextId": self.context }),
            soon,
        );
        self.browser.events.clear();
    }
}
