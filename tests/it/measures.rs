//! Each measure with a page that keeps the design and one that does not.

use std::sync::Arc;

use serde_json::{Value, json};

use cwbq::check::check;
use cwbq::design::{Design, DesignCheck};
use cwbq::folder::Folder;
use cwbq::gather::PageSeen;
use cwbq::measures::{self, Looked};
use cwbq::report::{Report, State, Who};

use crate::{Temp, corpus, failed, options};

fn design_file() -> Design {
    let text = std::fs::read_to_string(corpus().join("design.json")).expect("design");
    Design::parse(&text).expect("design")
}

/// The corpus design cut down to some measures, so a test loads only the screens it needs.
fn only(measures: &[&str]) -> Design {
    let mut design = design_file();
    design
        .checks
        .retain(|c| measures.contains(&c.measure.as_str()));
    assert!(!design.checks.is_empty(), "nothing to test on");
    design
}

fn good(file: &str) -> String {
    std::fs::read_to_string(corpus().join("good").join(file)).expect(file)
}

fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "nothing to plant {to:?} on");
    text.replace(from, to)
}

/// A folder of the good page and one broken copy per case: `(check id, page, what, instead)`.
/// The pages share the good style sheet unless the case changes a copy of it.
fn planted(cases: &[(&str, &str, &str, &str)]) -> Temp {
    let t = Temp::new(&[]);
    // Without the good folder's policy, which would refuse the inline styles planted below.
    for file in ["index.html", "style.css", "dot.svg"] {
        t.write(file, good(file));
    }
    t.write(
        "card.png",
        std::fs::read(corpus().join("good/card.png")).expect("png"),
    );
    let html = good("index.html");
    let css = good("style.css");
    for (_, page, what, instead) in cases {
        if html.contains(what) {
            t.write(page, replaced(&html, what, instead));
        } else {
            let sheet = page.replace(".html", ".css");
            t.write(&sheet, replaced(&css, what, instead));
            t.write(page, replaced(&html, "style.css", &sheet));
        }
    }
    t
}

fn judge(design: &Design, t: &Temp, cases: &[(&str, &str, &str, &str)]) -> Report {
    let report = check(t.path(), Some(design), None, &options()).expect("runs");
    for (id, page, ..) in cases {
        assert!(
            !failed(&report.checks, id, page).is_empty(),
            "{page} should break {id}: {:#?}",
            report
                .checks
                .iter()
                .filter(|c| c.id == *id)
                .collect::<Vec<_>>()
        );
    }
    for c in &design.checks {
        let wrong = failed(&report.checks, &c.id, "index.html");
        assert!(wrong.is_empty(), "the good page keeps {}: {wrong:#?}", c.id);
        assert!(
            !report
                .checks
                .iter()
                .any(|x| x.id == c.id && x.state == State::Unproven),
            "{} stayed unproven: {:#?}",
            c.id,
            report.checks
        );
    }
    report
}

#[test]
fn layout_width_lines_sections_reflow_and_targets() {
    let cases = [
        (
            "cdsq.web.content-width",
            "width.html",
            "max-width: 960px",
            "max-width: 700px",
        ),
        (
            "cdsq.web.measure",
            "lines.html",
            "max-width: 65ch",
            "max-width: 25ch",
        ),
        (
            "cdsq.web.section-budget",
            "sections.html",
            "<footer>",
            "</main><main hidden><footer>",
        ),
        (
            "cdsq.web.whole.web.reflow",
            "reflow.html",
            "<h1>Weekly cleanup</h1>",
            "<h1>Weekly cleanup</h1><div style=\"width:340px\">wide</div>",
        ),
        (
            "cdsq.ui.target-size",
            "target.html",
            "<footer><p>",
            "<footer><p><button style=\"width:12px;height:12px;padding:0;border:0\" aria-label=\"x\"></button></p><p>",
        ),
    ];
    // A <main> with one section only, for the budget of two to four.
    let mut cases = cases.to_vec();
    cases[2] = (
        "cdsq.web.section-budget",
        "sections.html",
        "<section id=\"setup\">",
        "<div id=\"setup\">",
    );
    let t = planted(&cases);
    let html = std::fs::read_to_string(t.path().join("sections.html")).expect("page");
    let html = replaced(&html, "</code></pre>\n</section>", "</code></pre>\n</div>");
    t.write("sections.html", html);
    let design = only(&[
        "layout.content_width",
        "type.line_measure",
        "web.section_count",
        "web.reflow",
        "layout.target_size",
    ]);
    judge(&design, &t, &cases);
}

#[test]
fn colours_polarity_contrast_and_typefaces() {
    let cases = [
        (
            "cdsq.look.ground",
            "ground.html",
            "background: #ffffff; color: #111111",
            "background: #f0e0d0; color: #111111",
        ),
        (
            "cdsq.look.ink",
            "ink.html",
            "color: #111111",
            "color: #333355",
        ),
        (
            "cdsq.look.accent",
            "accent.html",
            "a { color: #0b57d0; }",
            "a { color: #a0140b; }",
        ),
        (
            "cdsq.look.polarity",
            "polarity.html",
            "background: #ffffff; color: #111111",
            "background: #101010; color: #eeeeee",
        ),
        (
            "cdsq.look.contrast-min",
            "contrast.html",
            "color: #111111",
            "color: #999999",
        ),
        (
            "cdsq.look.display-face",
            "display.html",
            "h1, h2 { font-family: system-ui",
            "h1, h2 { font-family: cursive",
        ),
        (
            "cdsq.look.body-face",
            "body.html",
            "16px/1.5 Georgia",
            "16px/1.5 Verdana",
        ),
        (
            "cdsq.look.mono-face",
            "mono.html",
            "font-family: ui-monospace",
            "font-family: Courier",
        ),
        (
            "cdsq.look.type-base",
            "size.html",
            "16px/1.5 Georgia",
            "14px/1.5 Georgia",
        ),
        (
            "cdsq.look.whole.colour.contrast_composited",
            "wash.html",
            "<footer><p>",
            "<footer style=\"background: rgba(0, 0, 0, 0.55)\"><p>",
        ),
        (
            "cdsq.look.whole.colour.contrast_composited",
            "dimmed.html",
            "<footer><p>",
            "<footer style=\"opacity: 0.9\"><p>",
        ),
    ];
    let t = planted(&cases);
    // Without the accent, the button's fill and the accented dot have to go as well.
    let css = std::fs::read_to_string(t.path().join("accent.css")).expect("sheet");
    t.write(
        "accent.css",
        replaced(&css, "background: #0b57d0", "background: #a0140b"),
    );
    let html = std::fs::read_to_string(t.path().join("accent.html")).expect("page");
    t.write(
        "accent.html",
        replaced(&html, "src=\"dot.svg\"", "src=\"card.png\""),
    );
    let design = only(&[
        "colour.srgb",
        "colour.polarity",
        "colour.contrast",
        "colour.contrast_composited",
        "type.font_family",
        "type.font_size",
    ]);
    judge(&design, &t, &cases);
}

/// A page may turn dark by a `<meta>` alone; the text must then be judged on the dark canvas the
/// browser paints, not on white.
#[test]
fn the_canvas_is_the_one_the_browser_paints() {
    let t = Temp::new(&[(
        "index.html",
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"color-scheme\" content=\"light dark\"><title>T</title></head>\
<body><main><h1>Plain</h1></main></body></html>",
    )]);
    let design = only(&["colour.contrast"]);
    let report = check(t.path(), Some(&design), None, &options()).expect("runs");
    let found = report
        .checks
        .iter()
        .find(|c| c.id == "cdsq.look.contrast-min")
        .expect("checked");
    assert_eq!(found.state, State::Passed, "{found:#?}");
}

#[test]
fn weight_fonts_landmarks_and_alt_text() {
    let cases = [
        (
            "cdsq.web.weight-budget",
            "weight.html",
            "<img src=\"dot.svg\"",
            "<img src=\"heavy.png\" alt=\"heavy\" width=\"16\" height=\"16\"><img src=\"dot.svg\"",
        ),
        (
            "cdsq.web.font-loading",
            "fonts.html",
            "body { margin: 0;",
            "@font-face { font-family: Own; src: url(own.woff2); } h2 { font-family: Own, system-ui !important; } body { margin: 0;",
        ),
        (
            "cdsq.web.whole.web.landmarks",
            "landmarks.html",
            "<h1>Weekly cleanup</h1>",
            "",
        ),
        (
            "cdsq.web.whole.web.alt_text",
            "alt.html",
            "alt=\"a dot\"",
            "alt=\"  \"",
        ),
    ];
    let t = planted(&cases);
    // Bytes no compression shrinks: 250 KB against a budget of 170.
    let mut x = 1u32;
    let noise: Vec<u8> = (0..250_000)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (x >> 16) as u8
        })
        .collect();
    t.write("heavy.png", noise);
    t.write("own.woff2", "not really a font");
    let design = only(&[
        "web.transfer_kb",
        "web.font_loading",
        "web.landmarks",
        "web.alt_text",
    ]);
    judge(&design, &t, &cases);
}

#[test]
fn fonts_from_another_host_are_not_self_hosted() {
    let mut design = only(&["web.font_loading"]);
    let t = planted(&[(
        "cdsq.web.font-loading",
        "cdn.html",
        "<link rel=\"stylesheet\" href=\"style.css\">",
        "<link rel=\"stylesheet\" href=\"style.css\"><link rel=\"stylesheet\" href=\"https://fonts.example.invalid/css\">",
    )]);
    let state = |design: &Design, page: &str| {
        let report = check(t.path(), Some(design), None, &options()).expect("runs");
        failed(&report.checks, "cdsq.web.font-loading", page).is_empty()
    };
    // system-only: judged by the case above. external-cdn: the good page breaks it.
    design.checks[0].value = Some(json!("external-cdn"));
    assert!(state(&design, "cdn.html"), "a foreign font sheet is a CDN");
    assert!(!state(&design, "index.html"), "no font from elsewhere");
    design.checks[0].value = Some(json!("self-hosted"));
    assert!(
        !state(&design, "cdn.html"),
        "a foreign font sheet is not self-hosted"
    );
    assert!(
        !state(&design, "index.html"),
        "no webfont at all is not self-hosted"
    );
}

fn check_of(measure: &str, value: Value) -> DesignCheck {
    DesignCheck {
        id: format!("cdsq.test.{measure}"),
        category: "web".into(),
        field: "test".into(),
        measure: measure.into(),
        value: Some(value),
        who: Who::Code,
        ..DesignCheck::default()
    }
}

/// A measure that only reads files, asked directly.
fn from_files(t: &Temp, measure: &str, value: Value) -> Vec<State> {
    let folder = Arc::new(Folder::read(t.path()).expect("folder"));
    let pages: Vec<PageSeen> = folder
        .pages()
        .into_iter()
        .map(|p| PageSeen {
            page: p.to_owned(),
            shots: vec![],
        })
        .collect();
    let design = Design::default();
    let looked = Looked {
        folder: &folder,
        design: &design,
        pages: &pages.iter().collect::<Vec<_>>(),
        origin: "http://127.0.0.1:1",
    };
    let take = measures::table(measure).expect("in the table");
    take(&check_of(measure, value), &looked)
        .found
        .iter()
        .map(|f| f.state)
        .collect()
}

#[test]
fn a_share_card_is_complete_or_not() {
    let t = Temp::new(&[]);
    t.write(
        "card.png",
        std::fs::read(corpus().join("good/card.png")).expect("png"),
    );
    let meta = |extra: &str| {
        format!(
            "<head><title>T</title><meta name=description content=d><meta property=og:title content=t><meta property=og:description content=d><meta property=og:url content=https://example.invalid/>{extra}</head>"
        )
    };
    let large = meta(
        "<meta property=og:image content=https://example.invalid/card.png><meta name=twitter:card content=summary_large_image>",
    );
    let article = meta(
        "<meta property=og:image content=https://example.invalid/card.png><meta property=og:type content=article><meta property=article:author content=a>",
    );
    let square = meta(
        "<meta property=og:image content=https://cdn.example.invalid/c.png><meta property=og:image:width content=100><meta property=og:image:height content=100>",
    );
    let plain = "<head><title>T</title><meta name=description content=d></head>".to_owned();
    for (profile, keeps, breaks) in [
        ("large-card", &large, &plain),
        ("article-card", &article, &large),
        ("summary-only", &square, &large),
        ("minimal", &plain, &large),
    ] {
        t.write("index.html", keeps);
        assert_eq!(
            from_files(&t, "web.share_card", json!(profile)),
            [State::Passed],
            "{profile}"
        );
        t.write("index.html", breaks);
        assert_eq!(
            from_files(&t, "web.share_card", json!(profile)),
            [State::Failed],
            "{profile}"
        );
    }
    t.write("index.html", large.replace("card.png", "gone.png"));
    assert_eq!(
        from_files(&t, "web.share_card", json!("large-card")),
        [State::Failed]
    );
}

#[test]
fn machine_views_are_there_and_sound_or_not() {
    let head = "<head><link rel=alternate type=application/rss+xml href=/rss.xml><script type=application/ld+json>{\"@context\":\"https://schema.org\"}</script></head><body>x</body>";
    let t = Temp::new(&[
        ("index.html", head),
        ("index.md", "# x"),
        ("rss.xml", "<rss version=\"2.0\"><channel/></rss>"),
        ("sitemap.xml", "<urlset/>"),
        ("llms.txt", "# Name\n"),
    ]);
    let all = json!([
        "rss-atom",
        "sitemap",
        "json-ld",
        "llms-txt",
        "markdown-twin"
    ]);
    assert_eq!(
        from_files(&t, "web.machine_views", all.clone()),
        [State::Passed; 5]
    );
    assert_eq!(
        from_files(&t, "web.machine_views", json!(["none"])),
        [State::Failed]
    );
    assert_eq!(
        from_files(&t, "web.machine_views", json!(["mcp-endpoint"])),
        [State::Unmeasured]
    );
    t.write(
        "index.html",
        "<head><script type=application/ld+json>{oops</script></head>",
    );
    t.write("rss.xml", "<rss><channel></rss>");
    t.write("sitemap.xml", "<html/>");
    t.write("llms.txt", "Name\n");
    std::fs::remove_file(t.path().join("index.md")).expect("remove");
    assert_eq!(from_files(&t, "web.machine_views", all), [State::Failed; 5]);
    let bare = Temp::new(&[("index.html", "<p>x</p>")]);
    assert_eq!(
        from_files(&bare, "web.machine_views", json!(["none"])),
        [State::Passed]
    );
}

#[test]
fn what_nobody_measures_or_answers_is_unproven() {
    let t = planted(&[]);
    let mut design = only(&["web.share_card"]);
    design
        .checks
        .push(check_of("colour.colourblind", json!(true)));
    design.checks.push(check_of("web.vitals", json!(true)));
    design.checks.push(DesignCheck {
        id: "cdsq.web.never".into(),
        who: Who::Model,
        ask: "Is it free of them?".into(),
        ..DesignCheck::default()
    });
    design.unchecked.push(cwbq::design::Unchecked {
        category: "web".into(),
        field: "new-field".into(),
    });
    let report = check(t.path(), Some(&design), None, &options()).expect("runs");
    assert_eq!(report.verdict, State::Unproven, "{:#?}", report.checks);
    assert!(report.unproven.contains(&"cdsq.web.never".to_owned()));
    assert_eq!(
        report.unmeasured,
        [
            "cdsq.test.colour.colourblind",
            "cdsq.test.web.vitals",
            "cdsq.web.new-field"
        ]
    );
    let info = report.design.expect("design");
    assert_eq!(info.provenance, design_file().provenance);
}
