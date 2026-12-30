//! The rules only a browser can judge, the browser itself and its limits.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cwbq::browser::Chromium;
use cwbq::browser::load::{Tab, View};
use cwbq::check::check;
use cwbq::folder::Folder;
use cwbq::report::State;
use cwbq::server::Server;

use crate::{Temp, failed, options, page};

/// Rule, the page that breaks it, and its body and head.
const BAD: &[(&str, &str, &str, &str)] = &[
    (
        "cwbq.overflow",
        "overflow.html",
        "",
        "<div style=\"width:1000px;height:20px;background:#ccc\"></div>",
    ),
    (
        "cwbq.offscreen",
        "offscreen.html",
        "<style>main{position:relative;overflow:hidden}</style>",
        "</main><div style=\"position:absolute;left:300px;top:60px;width:200px;height:20px;background:#ccc\">Out</div><main hidden>",
    ),
    (
        "cwbq.empty",
        "empty.html",
        "",
        "<section class=\"void\"> </section>",
    ),
    (
        "cwbq.image",
        "image.html",
        "",
        "<img src=\"broken.png\" alt=\"broken\" width=\"16\" height=\"16\">",
    ),
    (
        "cwbq.a11y",
        "a11y.html",
        "",
        "<p style=\"color:#aaa;background:#bbb\">Low contrast text.</p>",
    ),
    (
        "cwbq.console",
        "console.html",
        "",
        "<script>console.error('boom'); nothing();</script>",
    ),
    (
        "cwbq.request",
        "request.html",
        "",
        "<script src=\"gone.js\"></script><img src=\"https://cdn.example.invalid/a.png\" alt=\"a\">",
    ),
    (
        "cwbq.csp",
        "csp.html",
        "",
        "<p style=\"color:#000\">Styled though the policy forbids it.</p><script>1</script>",
    ),
    (
        "cwbq.placeholder",
        "placeholder.html",
        "",
        "<p id=\"p\"></p><script>document.getElementById('p').textContent = 'Version {{ version }}'</script>",
    ),
];

#[test]
fn every_rendered_rule_fails_its_bad_page_and_passes_the_good_ones() {
    let t = Temp::new(&[(
        "_headers",
        "/csp\n  Content-Security-Policy: default-src 'none'\n/good\n  Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; frame-ancestors 'none'\n",
    )]);
    let square = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"><rect width=\"16\" height=\"16\"/></svg>";
    t.write("dot.svg", square);
    // Keeps everything under a strict policy, which also means the probe ran under one.
    t.write(
        "good.html",
        page(
            "",
            "<section><h2>Part</h2><img src=\"dot.svg\" alt=\"a square\" width=\"16\" height=\"16\"><img src=\"dot.svg\" alt=\"\" loading=\"lazy\" width=\"16\" height=\"16\" style=\"display:block;margin-top:3000px\"><canvas width=\"10\" height=\"10\"></canvas></section>",
        ),
    );
    // Text that fades in over half a minute is measured at its end, not on the way.
    t.write(
        "animated.html",
        page(
            "<style>@keyframes in{from{color:#fff}to{color:#111}} @keyframes spin{to{transform:rotate(1turn)}} main p{animation:in 30s forwards} h1{animation:spin 9s infinite}</style>",
            // An open dialog stops a page until somebody closes it.
            "<script>alert('hello')</script>",
        ),
    );
    for (_, name, head, body) in BAD {
        t.write(name, page(head, body));
    }
    let report = check(t.path(), None, None, &options()).expect("runs");
    assert_eq!(report.verdict, State::Failed);
    for (rule, name, ..) in BAD {
        assert!(
            !failed(&report.checks, rule, name).is_empty(),
            "{name} should fail {rule}: {:#?}",
            report.checks
        );
        for good in ["good.html", "animated.html"] {
            let wrong = failed(&report.checks, rule, good);
            assert!(wrong.is_empty(), "{good} should keep {rule}: {wrong:#?}");
        }
    }
    assert_eq!(report.origins, ["cdn.example.invalid"]);
    for once in ["cwbq.console", "cwbq.request"] {
        let twice = failed(&report.checks, once, "csp.html");
        assert!(
            twice.is_empty(),
            "a policy refusal is said once: {twice:#?}"
        );
    }
    let csp: Vec<String> = failed(&report.checks, "cwbq.csp", "csp.html")
        .iter()
        .filter_map(|c| c.seen.as_ref()?.as_str().map(str::to_owned))
        .collect();
    assert!(csp.iter().any(|s| s.starts_with("style-src")), "{csp:?}");
    assert!(csp.iter().any(|s| s.starts_with("script-src")), "{csp:?}");
    assert!(report.unproven.contains(&"cwbq.design".to_owned()));
    for good in ["good.html", "animated.html"] {
        let open = report
            .checks
            .iter()
            .find(|c| c.page.as_deref() == Some(good) && c.state == State::Unproven);
        assert!(open.is_none(), "{good} was not looked at: {open:?}");
    }
}

#[test]
fn a_clean_page_passes_on_every_screen_and_the_same_fault_is_said_once() {
    let t = Temp::new(&[("index.html", &page("", ""))]);
    let mut all = options();
    all.widths = vec![360, 768, 1280];
    all.schemes = vec![false, true];
    let report = check(t.path(), None, None, &all).expect("runs");
    // Without a design the verdict can only be unproven, and only for that.
    assert_eq!(report.verdict, State::Unproven, "{:#?}", report.checks);
    assert_eq!(report.unproven, ["cwbq.design"]);

    t.write(
        "index.html",
        page("", "<img src=\"gone.png\" alt=\"gone\">"),
    );
    let report = check(t.path(), None, None, &all).expect("runs");
    let found = failed(&report.checks, "cwbq.image", "index.html");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].width, Some(360));
    let note = found[0].note.as_deref().unwrap_or("");
    assert!(
        note.contains("360 light") && note.contains("1280 dark"),
        "{note}"
    );
}

#[test]
fn without_axe_core_or_a_browser_nothing_passes_for_lack_of_looking() {
    let t = Temp::new(&[("index.html", &page("", ""))]);
    let mut no_axe = options();
    no_axe.gather.axe = None;
    let report = check(t.path(), None, None, &no_axe).expect("runs");
    assert!(report.unproven.contains(&"cwbq.a11y".to_owned()));

    let mut no_browser = options();
    no_browser.gather.launch.chromium = "/nonexistent/chromium".into();
    let report = check(t.path(), None, None, &no_browser).expect("runs");
    assert_eq!(report.verdict, State::Unproven);
    for rule in cwbq::rendered::RULES {
        assert!(
            !report
                .checks
                .iter()
                .any(|c| c.id == rule && c.state == State::Passed && rule != "cwbq.placeholder"),
            "{rule} passed without a browser"
        );
    }

    let nothing = Temp::new(&[("a.txt", "no page")]);
    let report = check(nothing.path(), None, None, &options()).expect("runs");
    assert_eq!(report.verdict, State::Failed);
    assert!(report.unproven.contains(&"cwbq.overflow".to_owned()));
}

/// Whether any process still belongs to this run of the browser.
fn alive(profile: &Path) -> bool {
    let needle = profile.to_string_lossy().into_owned();
    std::fs::read_dir("/proc")
        .expect("proc")
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .any(|e| {
            std::fs::read(e.path().join("cmdline"))
                .is_ok_and(|c| String::from_utf8_lossy(&c).contains(&needle))
        })
}

#[test]
fn a_hanging_page_is_cut_off_and_the_browser_leaves_nothing_behind() {
    let hang = page("", "<script>for(;;){}</script>");
    let t = Temp::new(&[("index.html", &hang)]);
    let mut short = options();
    short.gather.step = Duration::from_secs(8);
    let server = Server::start(Arc::new(Folder::read(t.path()).expect("folder"))).expect("server");
    let mut browser = Chromium::start(
        &short.gather.launch,
        Instant::now() + Duration::from_secs(60),
    )
    .expect("chromium");
    let (_, profile) = browser.footprint();
    let profile = profile.to_path_buf();
    assert!(alive(&profile) && profile.is_dir());
    let view = View {
        width: 360,
        height: 800,
        dark: false,
    };
    let error = Tab::open(
        &mut browser,
        &format!("{}/", server.origin()),
        view,
        Duration::from_millis(50),
        Duration::from_secs(4),
    )
    .map(|_| ())
    .expect_err("never loads");
    assert!(error.contains("time limit"), "{error}");
    drop(browser);
    assert!(!profile.exists(), "the profile folder stays");
    assert!(!alive(&profile), "a browser process stays");

    let report = check(t.path(), None, None, &short).expect("runs");
    assert_eq!(report.verdict, State::Unproven, "{:#?}", report.checks);
    let overflow = report
        .checks
        .iter()
        .find(|c| c.id == "cwbq.overflow")
        .expect("entry");
    assert!(
        overflow
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("time limit")),
        "{overflow:?}"
    );
}

#[test]
fn webgl_is_drawn_in_software_never_by_the_graphics_card() {
    let t = Temp::new(&[("index.html", &page("", ""))]);
    let server = Server::start(Arc::new(Folder::read(t.path()).expect("folder"))).expect("server");
    let mut browser = Chromium::start(
        &options().gather.launch,
        Instant::now() + Duration::from_secs(60),
    )
    .expect("chromium");
    let view = View {
        width: 360,
        height: 800,
        dark: false,
    };
    let mut tab = Tab::open(
        &mut browser,
        &format!("{}/", server.origin()),
        view,
        Duration::from_millis(50),
        Duration::from_secs(60),
    )
    .expect("loads");
    let renderer = tab
        .eval("(() => { const g = document.createElement('canvas').getContext('webgl'); const i = g.getExtension('WEBGL_debug_renderer_info'); return String(g.getParameter(i ? i.UNMASKED_RENDERER_WEBGL : g.RENDERER)); })()")
        .expect("WebGL works");
    assert!(renderer.to_string().contains("SwiftShader"), "{renderer}");
}
