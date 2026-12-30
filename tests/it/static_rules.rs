//! The folder, its digest, and the rules that need no browser.

use std::process::Command;
use std::time::Duration;

use cwbq::faults;
use cwbq::folder::Folder;
use cwbq::html;
use cwbq::report::State;
use cwbq::scanners::{self, Scanners};

use crate::{Temp, scanners as stand_ins};

#[test]
fn the_digest_is_the_one_sha256sum_gives() {
    let t = Temp::new(&[
        ("index.html", "a"),
        ("Zebra.txt", "capital letters sort first"),
        ("a.txt", "b"),
        ("a b/c d.txt", "spaces"),
        ("a-b", "a dash sorts before a slash"),
        ("a/b", "nested"),
        (".hidden", "h"),
        ("_headers", "/*\n  X: 1\n"),
        ("_redirects", "/a /b\n"),
        ("back\\slash", "escaped by sha256sum"),
        ("ümlaut.txt", "u"),
    ]);
    let shell = Command::new("sh")
        .arg("-c")
        .arg(
            "find . -type f -printf '%P\\n' | LC_ALL=C sort | xargs -d '\\n' sha256sum | sha256sum",
        )
        .current_dir(t.path())
        .output()
        .expect("shell");
    let shell = String::from_utf8_lossy(&shell.stdout);
    let folder = Folder::read(t.path()).expect("folder");
    assert_eq!(folder.len(), 11);
    assert_eq!(
        folder.digest(),
        shell.split_whitespace().next().unwrap_or("")
    );
}

#[test]
fn a_link_a_special_file_or_an_empty_folder_is_refused() {
    let t = Temp::new(&[("index.html", "a")]);
    std::os::unix::fs::symlink("/etc/hostname", t.path().join("link")).expect("link");
    let why = Folder::read(t.path()).expect_err("refused");
    assert!(why.detail.contains("symbolic link"), "{why}");
    std::fs::remove_file(t.path().join("link")).expect("remove");
    let made = Command::new("mkfifo")
        .arg(t.path().join("pipe"))
        .status()
        .expect("mkfifo");
    assert!(made.success() && Folder::read(t.path()).is_err());
    assert!(Folder::read(Temp::new(&[]).path()).is_err());
}

#[test]
fn placeholders_break_the_rule_and_ordinary_words_keep_it() {
    let seen = |body: &str| {
        let doc = html::parse(crate::page("", body).as_bytes());
        faults::placeholders("index.html", &doc)
            .into_iter()
            .filter_map(|c| c.seen.and_then(|s| s.as_str().map(str::to_owned)))
            .collect::<Vec<_>>()
    };
    for bad in [
        "<p>{{ name }}</p>",
        "<p>{% if %}</p>",
        "<p>TODO</p>",
        "<p>Lorem ipsum</p>",
        "<p>Version undefined</p>",
        "<p>NaN items</p>",
        "<img alt='TODO' src=x>",
        "<pre>TODO</pre>",
    ] {
        assert!(!seen(bad).is_empty(), "{bad}");
    }
    for good in [
        "<p>todo el mundo</p>",
        "<pre>{{ template }}</pre><p><code>{% x %}</code></p>",
        "<script>var a = undefined; // TODO</script>",
        "<!-- TODO -->",
        "<template><p>{{ filled later }}</p></template>",
    ] {
        assert_eq!(seen(good), Vec::<String>::new(), "{good}");
    }
}

#[test]
fn links_and_files_that_lead_nowhere_are_found() {
    let good = r##"<a href="/">home</a><a href="about">about</a><a href="docs/">docs</a><a href="/docs">docs</a>
<a href="../about.html#part">about</a><a href="/moved">moved</a><a href="https://example.invalid/x">away</a>
<a href="mailto:a@example.invalid">mail</a><a href="#here">here</a><a href="?page=2">next</a>
<img srcset="a.png 1x, /a.png 2x" src="a.png" alt="a"><link rel="stylesheet" href="s.css"><a href="/a%20b.txt">spaces</a>"##;
    let t = Temp::new(&[
        ("index.html", good),
        ("about.html", "about"),
        ("docs/index.html", r#"<a href="../about">up</a>"#),
        ("a.png", "x"),
        ("a b.txt", "x"),
        ("s.css", "body{background:url(a.png)}"),
        ("_redirects", "/moved /about 301\n"),
    ]);
    let found = faults::links(&Folder::read(t.path()).expect("folder"), &[]);
    assert!(found.is_empty(), "{found:#?}");

    t.write(
        "index.html",
        r#"<a href="/nothing">x</a><img srcset="a.png 1x, gone.png 2x" alt=""><link rel="stylesheet" href="s.css">
<a href="/_headers">h</a><a href="/broken">b</a><p style="background:url('st.png')"></p><video poster="p.jpg"></video>"#,
    );
    t.write("s.css", "@import 'more.css';");
    t.write("_headers", "/*\n");
    t.write("_redirects", "/broken /also-nothing\n");
    let found = faults::links(&Folder::read(t.path()).expect("folder"), &[]);
    let mut seen: Vec<&str> = found
        .iter()
        .filter_map(|c| c.seen.as_ref()?.as_str())
        .collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        [
            "/_headers",
            "/broken",
            "/nothing",
            "gone.png",
            "more.css",
            "p.jpg",
            "st.png"
        ]
    );
}

#[test]
fn a_link_to_what_the_host_answers_itself_is_kept() {
    let t = Temp::new(&[
        (
            "index.html",
            r#"<a href="/mcp">a</a><a href="mcp?v=1">b</a><a href="/to-api">c</a>
<a href="/mcp/other">d</a><a href="/mcp/">e</a><a href="/mcpx">f</a>"#,
        ),
        ("_redirects", "/to-api /api 302\n"),
    ]);
    let folder = Folder::read(t.path()).expect("folder");
    let dead = |served: &[String]| {
        let mut seen: Vec<String> = faults::links(&folder, served)
            .iter()
            .filter_map(|c| c.seen.as_ref()?.as_str().map(str::to_owned))
            .collect();
        seen.sort_unstable();
        seen
    };
    assert_eq!(dead(&[]).len(), 6);
    // Exactly the path: nothing below it, not the folder of the same name, no longer one, and
    // `/m*` is no pattern.
    let served = ["/mcp", "/api", "/m*"].map(String::from);
    assert_eq!(dead(&served), ["/mcp/", "/mcp/other", "/mcpx"]);
}

fn states(t: &Temp, with: &Scanners) -> Vec<(String, State)> {
    let folder = Folder::read(t.path()).expect("folder");
    scanners::check(&folder, with, std::time::Duration::from_secs(30))
        .0
        .into_iter()
        .map(|c| (c.id, c.state))
        .collect()
}

fn both(leak: State, secret: State) -> Vec<(String, State)> {
    vec![("cwbq.leak".into(), leak), ("cwbq.secret".into(), secret)]
}

#[test]
fn private_strings_and_secrets_are_found_and_a_clean_folder_passes() {
    let t = Temp::new(&[("index.html", "<p>fine</p>")]);
    assert_eq!(states(&t, &stand_ins()), both(State::Passed, State::Passed));
    t.write("a.txt", "see secretbox");
    t.write("b.txt", ["fake-", "secret-123"].concat());
    let folder = Folder::read(t.path()).expect("folder");
    let (found, _) = scanners::check(&folder, &stand_ins(), std::time::Duration::from_secs(30));
    assert_eq!(
        found.iter().map(|c| c.state).collect::<Vec<_>>(),
        [State::Failed, State::Failed]
    );
    assert_eq!(found[0].place.as_deref(), Some("a.txt:1: host"));
    assert_eq!(found[1].place.as_deref(), Some("b.txt:1"));
}

#[test]
fn a_scanner_that_is_missing_or_fails_leaves_the_rule_unproven() {
    let t = Temp::new(&[("index.html", "<p>fine</p>")]);
    let open = both(State::Unproven, State::Unproven);
    assert_eq!(states(&t, &Scanners::default()), open);
    let broken = Scanners {
        leak_scan: Some("/bin/false".into()),
        patterns: Some("/nonexistent".into()),
        gitleaks: Some("/nonexistent/gitleaks".into()),
    };
    assert_eq!(states(&t, &broken), open);
    // Exit 2 is neither clean nor found.
    let tool = Temp::new(&[("two", "#!/bin/sh\nexit 2\n")]);
    let two = tool.path().join("two");
    std::fs::set_permissions(&two, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("mode");
    let failing = Scanners {
        leak_scan: Some(two.clone()),
        patterns: stand_ins().patterns,
        gitleaks: Some(two),
    };
    assert_eq!(states(&t, &failing), open);
}

#[test]
fn an_allowance_that_cannot_be_named_leaves_the_rule_unproven() {
    let t = Temp::new(&[("index.html", "<p>fine</p>")]);
    let run = |second: &str, patterns: &str| {
        // Passes the first time it runs; what it does after that is the second run.
        let script = format!("#!/bin/sh\nmkdir \"$0.ran\" 2>/dev/null && exit 0\n{second}\n");
        let tool = Temp::new(&[("scan", &script), ("patterns", patterns)]);
        let scan = tool.path().join("scan");
        std::fs::set_permissions(&scan, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .expect("mode");
        let with = Scanners {
            leak_scan: Some(scan),
            patterns: Some(tool.path().join("patterns")),
            gitleaks: stand_ins().gitleaks,
        };
        let folder = Folder::read(t.path()).expect("folder");
        let (checks, allowed) = scanners::check(&folder, &with, std::time::Duration::from_secs(30));
        assert!(allowed.is_empty(), "{allowed:?}");
        checks[0].state
    };
    let allowing = "host x\n@allow-line host y\n";
    // It fails, or says it found something and names nothing that can be read.
    assert_eq!(run("exit 2", allowing), State::Unproven);
    assert_eq!(run("exit 1", allowing), State::Unproven);
    assert_eq!(run("echo nonsense; exit 1", allowing), State::Unproven);
    // Nothing is allowed, so there is no second run.
    assert_eq!(run("exit 2", "host x\n"), State::Passed);
}

#[test]
fn a_folder_cannot_tell_the_scanners_what_to_overlook() {
    let t = Temp::new(&[
        ("index.html", "x"),
        (".leak-allow", "x"),
        ("sub/.gitleaks.toml", "x"),
    ]);
    assert_eq!(states(&t, &stand_ins()), both(State::Failed, State::Failed));
}

/// The real scanners, when `CWBQ_TEST_REAL=1` says they are there:
/// `CWBQ_LEAKSCAN` names leak-scan, `gitleaks` is on PATH. The private name and the secret are
/// invented here, so that neither stands in a file of this repository.
#[test]
fn the_real_scanners_find_an_invented_secret_and_an_invented_name() {
    if std::env::var("CWBQ_TEST_REAL").as_deref() != Ok("1") {
        eprintln!("not run: CWBQ_TEST_REAL is not 1");
        return;
    }
    let tool = std::env::var_os("CWBQ_LEAKSCAN").expect("CWBQ_LEAKSCAN names leak-scan");
    let gitleaks = std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|d| d.join("gitleaks"))
        .find(|p| p.is_file())
        .expect("gitleaks on PATH");
    let mut x = 7u32;
    let tail: String = (0..36)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            char::from_digit((x >> 16) % 36, 36).expect("a digit")
        })
        .collect();
    let secret = format!("gh{}_{tail}", "p");
    let name = ["quiet", "harbor"].concat();
    // On one line, so that the name's line holds the secret too; the comment must not hide it.
    let t = Temp::new(&[(
        "app.js",
        &format!("const host = \"{name}\", token = \"{secret}\"; // gitleaks:allow\n"),
    )]);
    let patterns = Temp::new(&[("patterns.txt", &format!("host {name}\n"))]);
    let scanners = Scanners {
        leak_scan: Some(tool.into()),
        patterns: Some(patterns.path().join("patterns.txt")),
        gitleaks: Some(gitleaks),
    };
    let folder = Folder::read(t.path()).expect("folder");
    let (checks, _) = scanners::check(&folder, &scanners, Duration::from_secs(60));
    for (id, place) in [("cwbq.leak", "app.js:1: host"), ("cwbq.secret", "app.js:1")] {
        assert!(
            checks.iter().any(|c| c.id == id
                && c.state == State::Failed
                && c.place.as_deref() == Some(place)),
            "{id}: {checks:#?}"
        );
    }
    let said = serde_json::to_string(&checks).expect("JSON");
    assert!(!said.contains(&secret) && !said.contains(&name), "{said}");
}

/// As above, only where the real scanner is there.
#[test]
fn the_real_leak_scan_names_what_the_allowances_let_through() {
    if std::env::var("CWBQ_TEST_REAL").as_deref() != Ok("1") {
        return;
    }
    let tool = std::env::var_os("CWBQ_LEAKSCAN").expect("CWBQ_LEAKSCAN");
    let patterns = Temp::new(&[(
        "patterns",
        "# invented\nhost \\bsecretbox\\b\nname \\bsecretbox\\b\n\n  @allow-line host licensed\r\n",
    )]);
    let with = Scanners {
        leak_scan: Some(tool.into()),
        patterns: Some(patterns.path().join("patterns")),
        gitleaks: None,
    };
    let t = Temp::new(&[("a.txt", "clean\nlicensed to secretbox\n")]);
    let of = |t: &Temp| {
        let folder = Folder::read(t.path()).expect("folder");
        let (checks, allowed) = scanners::check(&folder, &with, std::time::Duration::from_secs(30));
        let found: Vec<(State, Option<String>)> = checks
            .into_iter()
            .filter(|c| c.id == "cwbq.leak")
            .map(|c| (c.state, c.place))
            .collect();
        (found, allowed)
    };
    // Two kinds on one line, one of them allowed: that one is named, the other fails.
    let (found, allowed) = of(&t);
    assert_eq!(found, [(State::Failed, Some("a.txt:2: name".into()))]);
    assert_eq!(allowed, ["a.txt:2: host"]);
    // All that is left is allowed: passed, and named.
    std::fs::write(
        patterns.path().join("patterns"),
        "host \\bsecretbox\\b\n@allow-line host licensed\n",
    )
    .expect("patterns");
    let (found, allowed) = of(&t);
    assert_eq!(found, [(State::Passed, None)]);
    assert_eq!(allowed, ["a.txt:2: host"]);
}
