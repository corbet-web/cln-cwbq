//! The program itself: exit codes, files, answers and pictures, and the documented shapes.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

use cwbq::report::{Report, State};

use crate::{Temp, axe, chromium, corpus, manifest, page};

fn cwbq(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cwbq"))
        .args(args)
        .env("CWBQ_CHROMIUM", chromium())
        .env("CWBQ_AXE", axe())
        .env("CWBQ_OFFLINE", "1")
        .env("CWBQ_LEAKSCAN", corpus().join("tools/leak-scan"))
        .env(
            "CWBQ_LEAK_PATTERNS",
            corpus().join("tools/leak-patterns.txt"),
        )
        // The stand-in is found on PATH like the real one.
        .env(
            "PATH",
            format!(
                "{}:{}",
                corpus().join("tools").display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .output()
        .expect("runs")
}

fn text(path: &Path) -> &str {
    path.to_str().expect("UTF-8")
}

#[test]
fn design_answers_verdicts_and_exit_codes() {
    let good = corpus().join("good");
    let design = corpus().join("design.json");
    let work = Temp::new(&[]);
    let out = work.path().join("look");
    let looked = cwbq(&[
        "look",
        text(&good),
        "--design",
        text(&design),
        "--out",
        text(&out),
    ]);
    assert!(looked.status.success(), "{looked:?}");
    let questions: cwbq::look::Questions =
        serde_json::from_slice(&std::fs::read(out.join("questions.json")).expect("questions"))
            .expect("shape");
    assert_eq!(questions.questions.len(), 2);
    let pictures = &questions.questions[0].pictures;
    assert_eq!(pictures.len(), 8);
    for name in pictures {
        let bytes = std::fs::read(out.join(name)).expect(name);
        assert!(bytes.starts_with(b"\x89PNG"), "{name}");
    }

    let digest = String::from_utf8_lossy(&cwbq(&["digest", text(&good)]).stdout)
        .trim()
        .to_owned();
    assert_eq!(digest, questions.digest);
    let asked_of = questions.design.clone();
    let answers = work.path().join("answers.json");
    let report = work.path().join("report.json");
    let say = |who: &str, digest: &str, second: &str| {
        let by = match who {
            "model" => json!({"who": who, "maker": "maker", "model": "model-1"}),
            _ => json!({"who": who}),
        };
        let value = json!({"contract": 1, "digest": digest, "design": asked_of, "by": by, "answers": [
            {"id": "cdsq.web.character", "answer": "yes"},
            {"id": "cdsq.web.signature", "answer": second, "note": "looked"}]});
        std::fs::write(&answers, value.to_string()).expect("answers");
        let done = cwbq(&[
            "check",
            text(&good),
            "--design",
            text(&design),
            "--answers",
            text(&answers),
            "--report",
            text(&report),
            "--place",
            "org/site",
            "--json",
        ]);
        let printed: Report = serde_json::from_slice(&done.stdout).expect("a report");
        let written: Report =
            serde_json::from_slice(&std::fs::read(&report).expect("report")).expect("a report");
        assert_eq!(printed.folder.digest, written.folder.digest);
        // Beside the report, one line, replaced by the next run. A build that does not know its
        // commit writes none and says so.
        let beside = report.with_file_name("judged.json");
        if cwbq::judged::BUILT_FROM.is_none() {
            assert!(!beside.exists());
            assert_eq!(
                String::from_utf8_lossy(&done.stderr),
                "No judged.json was written: this build of cwbq does not know its commit.\n"
            );
        } else {
            let line = std::fs::read_to_string(&beside).expect("line");
            assert_eq!(line.lines().count(), 1, "{line}");
            let line: Value = serde_json::from_str(&line).expect("JSON");
            caie::JudgedEvent::from_value(line.clone()).expect("a line caie takes");
            let digest = format!("sha256:{}", printed.folder.digest);
            assert_eq!(line["piece"]["digest"], json!(digest));
            let asked = line["checks"]
                .as_array()
                .expect("checks")
                .iter()
                .find(|c| c["id"] == "cdsq.web.character")
                .expect("asked");
            let judge = match who {
                _ if printed.unproven.contains(&"cdsq.web.character".to_owned()) => Value::Null,
                "model" => json!({"maker": "maker", "model": "model-1"}),
                _ => json!("person"),
            };
            assert_eq!(asked["judge"], judge);
        }
        (done.status.code(), printed)
    };
    let (code, r) = say("person", &digest, "yes");
    assert_eq!(
        (code, r.verdict),
        (Some(0), State::Passed),
        "{:#?}",
        r.checks
    );
    let (code, r) = say("person", &digest, "no");
    assert_eq!((code, r.verdict), (Some(1), State::Failed));
    // What only a person can say stays open without holding the page up.
    let (code, r) = say("person", &digest, "cannot-tell");
    assert_eq!((code, r.verdict), (Some(0), State::Passed));
    assert_eq!(r.unmeasured, ["cdsq.web.signature"]);
    assert!(
        r.text()
            .contains(", 1 that only a person can say: cdsq.web.signature;"),
        "{}",
        r.text()
    );
    // A model may not answer for a person: its yes is not taken, and its no neither.
    for answer in ["yes", "no"] {
        let (code, r) = say("model", &digest, answer);
        assert_eq!(code, Some(0), "{answer}");
        assert_eq!(r.unmeasured, ["cdsq.web.signature"]);
    }
    // Answers about another state of the folder count for nothing: the question for a model
    // blocks again.
    let (code, r) = say("person", "0", "yes");
    assert_eq!(code, Some(3));
    assert_eq!(r.unproven, ["cdsq.web.character"]);
    assert_eq!(r.unmeasured, ["cdsq.web.signature"]);
}

#[test]
fn without_a_place_no_line_is_written_and_that_is_said() {
    let work = Temp::new(&[]);
    let report = work.path().join("report.json");
    let good = corpus().join("good");
    let done = cwbq(&["check", text(&good), "--report", text(&report)]);
    assert_eq!(done.status.code(), Some(3), "{done:?}");
    assert!(report.is_file());
    assert!(!report.with_file_name("judged.json").exists());
    assert_eq!(
        String::from_utf8_lossy(&done.stderr),
        "No judged.json was written: --place was not given.\n"
    );
}

#[test]
fn the_version_names_the_commit_it_was_built_from() {
    let done = cwbq(&["--version"]);
    assert!(done.status.success(), "{done:?}");
    let commit = cwbq::judged::BUILT_FROM.unwrap_or("commit unknown");
    assert_eq!(
        String::from_utf8_lossy(&done.stdout),
        format!("cwbq {} ({commit})\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_served_path_is_kept_only_when_it_is_said_and_the_report_names_it() {
    let t = Temp::new(&[(
        "index.html",
        &page("", r#"<p><a href="/mcp">endpoint</a></p>"#),
    )]);
    let report = |more: &[&str]| -> Report {
        let mut args = vec!["check", text(t.path()), "--json"];
        args.extend(more);
        serde_json::from_slice(&cwbq(&args).stdout).expect("a report")
    };
    let link = |r: &Report| {
        r.checks
            .iter()
            .find(|c| c.id == "cwbq.link")
            .map(|c| c.state)
    };
    let without = report(&[]);
    assert_eq!(link(&without), Some(State::Failed));
    assert!(without.served.is_empty());
    let with = report(&["--served", "/unused", "--served", "/mcp"]);
    assert_eq!(link(&with), Some(State::Passed));
    assert_eq!(with.served, ["/mcp", "/unused"]);
    assert!(
        with.text()
            .contains("Answered by the host (--served): /mcp, /unused")
    );
}

#[test]
fn what_cannot_run_is_a_problem_with_exit_code_2() {
    let t = Temp::new(&[("index.html", &page("", ""))]);
    let inside = t.path().join("report.json");
    let pictures = t.path().join("pictures");
    let design = corpus().join("design.json");
    for args in [
        vec!["check", "/nonexistent-folder"],
        vec!["check", text(t.path()), "--design", "/nonexistent.json"],
        vec!["check", text(t.path()), "--report", text(&inside)],
        vec!["check", text(t.path()), "--wrong"],
        vec!["check", text(t.path()), "--served", "mcp"],
        vec!["check", text(t.path()), "--served"],
        vec!["check", text(t.path()), "--place", "no-repository"],
        vec!["check", text(t.path()), "--previous", "abc"],
        vec![
            "look",
            text(t.path()),
            "--design",
            text(&design),
            "--out",
            text(&pictures),
        ],
        vec!["paint"],
    ] {
        let done = cwbq(&args);
        assert_eq!(done.status.code(), Some(2), "{args:?}");
        let problem: Value = serde_json::from_slice(&done.stderr).expect("a problem");
        assert!(
            problem["type"]
                .as_str()
                .is_some_and(|t| t.starts_with("urn:cwbq:"))
                && problem["title"].is_string()
                && problem["detail"].is_string(),
            "{problem}"
        );
    }
    assert!(!inside.exists() && !pictures.exists());
}

#[test]
fn the_example_report_and_its_schema_are_the_shape_that_is_written() {
    let read =
        |name: &str| std::fs::read_to_string(manifest().join("schema").join(name)).expect(name);
    let example: Value = serde_json::from_str(&read("report.example.json")).expect("JSON");
    let report: Report = serde_json::from_value(example.clone()).expect("the shape");
    assert_eq!(serde_json::to_value(&report).expect("back"), example);
    assert_eq!(report.verdict, cwbq::report::verdict(&report.checks));

    let schema: Value = serde_json::from_str(&read("report.schema.json")).expect("JSON");
    let keys = |v: &Value| {
        let mut k: Vec<String> = v.as_object().expect("object").keys().cloned().collect();
        k.sort();
        k
    };
    let mut full = report.checks[0].clone();
    full.page = Some("p".into());
    full.width = Some(1);
    full.wanted = Some(json!(1));
    full.seen = Some(json!(1));
    full.place = Some("w".into());
    full.reason = Some("r".into());
    full.note = Some("n".into());
    let full = serde_json::to_value(full).expect("check");
    let states = json!(["passed", "failed", "unproven", "unmeasured"]);
    assert_eq!(schema["$defs"]["state"]["enum"], states);
    assert_eq!(keys(&full), keys(&schema["$defs"]["check"]["properties"]));
    assert_eq!(keys(&example), keys(&schema["properties"]));
}
