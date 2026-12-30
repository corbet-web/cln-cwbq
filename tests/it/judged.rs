//! The line for `judged.json`, one test for each of its rules, and the real shape of
//! `cds checks --json` as a design file.

use serde_json::{Value, json};

use caie::{Judge, JudgeKind, JudgeModel, JudgedEvent};
use cwbq::check::check;
use cwbq::design::{Answers, Design, DesignCheck};
use cwbq::folder::Folder;
use cwbq::judged::{Told, judged};
use cwbq::report::{CONTRACT, Check, FolderInfo, Report, State, Tool, Who, verdict};

use crate::{corpus, options};

fn report(checks: Vec<Check>) -> Report {
    Report {
        contract: CONTRACT,
        tool: Tool {
            name: "cwbq".into(),
            version: "0".into(),
        },
        folder: FolderInfo {
            digest: "a".repeat(64),
            digest_is: "d".into(),
            files: 1,
        },
        design: None,
        verdict: verdict(&checks),
        unproven: Vec::new(),
        unmeasured: checks
            .iter()
            .filter(|c| c.state == State::Unmeasured)
            .map(|c| c.id.clone())
            .collect(),
        checks,
        origins: Vec::new(),
        served: Vec::new(),
        allowed: Vec::new(),
    }
}

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The line, read back as `caie` reads a gate's line: every one has to be accepted.
fn line(checks: Vec<Check>, design: Option<&Design>, told: Told) -> Value {
    let made = judged(&report(checks), design, &told, COMMIT).expect("a line");
    let value = serde_json::to_value(&made).expect("JSON");
    assert_eq!(JudgedEvent::from_value(value.clone()).expect("caie"), made);
    value
}

fn placed() -> Told {
    Told {
        place: "org/site".into(),
        ..Told::default()
    }
}

fn real() -> Design {
    let text = std::fs::read_to_string(corpus().join("design-real.json")).expect("design");
    Design::parse(&text).expect("the real shape")
}

#[test]
fn a_failed_check_is_the_pages_doing() {
    let v = line(
        vec![
            Check::failed("cwbq.link", "gone"),
            Check::unproven("cwbq.leak", "nobody"),
            Check::passed("cwbq.csp"),
        ],
        None,
        placed(),
    );
    assert_eq!(v["result"], "failed");
    assert_eq!(
        v["reasons"],
        json!([{"code": "cwbq.link", "cause": "model", "check": "cwbq.link"}])
    );
}

#[test]
fn what_stayed_open_is_ours_and_says_which_tool() {
    let v = line(
        vec![
            Check::untooled("cwbq.leak", "leak-scan", "not configured"),
            Check::unproven("cdsq.web.signature", "nobody has answered"),
            Check::passed("cwbq.csp"),
        ],
        None,
        placed(),
    );
    assert_eq!(v["result"], "void");
    assert_eq!(
        v["reasons"],
        json!([
            {"code": "leak-scan", "cause": "ours", "check": "cwbq.leak"},
            {"code": "unproven", "cause": "ours", "check": "cdsq.web.signature"}
        ])
    );
}

#[test]
fn what_nobody_can_measure_is_said_and_does_not_count() {
    let checks = vec![
        Check::passed("cwbq.link"),
        Check::unmeasured("cdsq.web.whole.web.vitals", "needs Lighthouse"),
    ];
    let r = report(checks.clone());
    assert_eq!(r.verdict, State::Passed);
    let last = r.text().lines().last().expect("a line").to_owned();
    assert!(
        last.starts_with("PASSED: 0 failed, 0 unproven, 1 passed, 1 that nobody can measure yet: cdsq.web.whole.web.vitals;"),
        "{last}"
    );
    // The line knows no such state: it says unproven, and is not void for it.
    let v = line(checks, None, placed());
    // `caie` takes a passed line with an unproven check in it.
    assert_eq!(v["result"], "passed");
    assert!(v.get("reasons").is_none());
    assert_eq!(v["checks"][1]["result"], "unproven");
    // Alone it proves nothing, and beside something open it changes nothing.
    assert_eq!(verdict(&[Check::unmeasured("a", "b")]), State::Unproven);
    assert_eq!(
        line(
            vec![
                Check::passed("cwbq.link"),
                Check::unmeasured("cdsq.a", "b"),
                Check::unproven("cwbq.leak", "nobody"),
            ],
            None,
            placed()
        )["reasons"],
        json!([{"code": "unproven", "cause": "ours", "check": "cwbq.leak"}])
    );
}

#[test]
fn a_pass_has_no_reasons() {
    let v = line(vec![Check::passed("cwbq.link")], None, placed());
    assert_eq!(v["result"], "passed");
    assert!(v.get("reasons").is_none());
    assert_eq!(v["event"], "judged");
    assert_eq!(v["version"], 1);
    assert_eq!(v["judge"], "code");
    assert_eq!(v["gate"]["name"], "corbet-web/cwbq");
    assert_eq!(v["gate"]["commit"], COMMIT);
}

#[test]
fn each_check_stands_once_with_its_worst_result_and_who_judged_it() {
    let mut yes = Check::passed("cdsq.web.signature");
    yes.judge = Some(Judge::Kind(JudgeKind::Person));
    let mut no = Check::failed("cdsq.web.never", "no");
    no.judge = Some(Judge::Model(JudgeModel {
        maker: "m".into(),
        model: "n".into(),
    }));
    let v = line(
        vec![
            Check::passed("cwbq.a11y"),
            Check::failed("cwbq.a11y", "one page"),
            Check::unproven("cwbq.a11y", "another"),
            yes,
            no,
        ],
        None,
        placed(),
    );
    assert_eq!(
        v["checks"],
        json!([
            {"id": "cwbq.a11y", "result": "failed"},
            {"id": "cdsq.web.signature", "result": "passed", "judge": "person"},
            {"id": "cdsq.web.never", "result": "failed", "judge": {"maker": "m", "model": "n"}}
        ])
    );
    // The line's own judge stays the program.
    assert_eq!(v["judge"], "code");
}

#[test]
fn what_is_not_said_is_left_out() {
    let v = line(vec![Check::passed("cwbq.link")], None, placed());
    assert_eq!(
        v["piece"],
        json!({"place": "org/site", "type": "web.page", "digest": format!("sha256:{}", "a".repeat(64))})
    );
    for absent in ["request_id", "made_by", "parts"] {
        assert!(v.get(absent).is_none(), "{absent}");
    }
    let v = line(
        vec![Check::passed("cwbq.link")],
        None,
        Told {
            kind: Some("web.site".into()),
            previous: Some(format!("sha256:{}", "0".repeat(64))),
            request_id: Some("r1".into()),
            model: Some("n".into()),
            ..placed()
        },
    );
    assert_eq!(v["piece"]["type"], "web.site");
    assert_eq!(v["piece"]["previous"], format!("sha256:{}", "0".repeat(64)));
    assert_eq!(v["request_id"], "r1");
    assert_eq!(v["made_by"], json!({"model": "n"}));
}

#[test]
fn the_parts_are_the_design_entries_and_the_checks_at_their_commits() {
    let design = real();
    let v = line(vec![Check::passed("cwbq.link")], Some(&design), placed());
    let p = &design.provenance;
    assert_eq!(
        v["parts"],
        json!([
            {"role": "design", "id": "cdsl:invented", "commit": p["entries"]["look"]["commit"]},
            {"role": "design", "id": "cdsw:invented", "commit": p["entries"]["web"]["commit"]},
            {"role": "checks", "id": "cdsq", "commit": p["cdsq"]["commit"]}
        ])
    );
}

#[test]
fn an_answer_names_a_person_or_a_model_with_its_maker() {
    let file = |by: Value| {
        json!({"contract": 1, "digest": "d", "design": "e", "by": by, "answers": []}).to_string()
    };
    for good in [
        json!({"who": "person"}),
        json!({"who": "model", "maker": "m", "model": "n"}),
    ] {
        assert!(Answers::parse(&file(good.clone())).is_ok(), "{good}");
    }
    for bad in [
        json!({"who": "code"}),
        json!({"who": "model", "model": "n"}),
        json!({"who": "model", "maker": " ", "model": "n"}),
        json!({"who": "person", "model": "n"}),
        json!({"who": "person", "name": "x"}),
    ] {
        assert!(Answers::parse(&file(bad.clone())).is_err(), "{bad}");
    }
}

/// The answer of a real `cds checks --json` run over an invented entry, its prose cut.
#[test]
fn a_real_design_file_is_read_and_nothing_in_it_passes_unlooked_at() {
    let mut design = real();
    design.checks.push(DesignCheck {
        id: "cdsq.outline.aim".into(),
        category: "outline".into(),
        field: "aim".into(),
        who: Who::Code,
        measure: "web.landmarks".into(),
        parts: vec![json!({"part": "opening", "value": "a"})],
        ..DesignCheck::default()
    });
    design.unchecked.push(cwbq::design::Unchecked {
        category: "web".into(),
        field: "new-field".into(),
    });
    let report = check(&corpus().join("good"), Some(&design), None, &options()).expect("runs");
    let of = |id: &str| {
        report
            .checks
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    };
    for (id, state, why) in [
        (
            "cdsq.look.ground",
            State::Unmeasured,
            "wanted as an example",
        ),
        ("cdsq.outline.aim", State::Unmeasured, "part by part"),
        (
            "cdsq.web.new-field",
            State::Unmeasured,
            "set in the design, no check exists",
        ),
        (
            "cdsq.look.radius",
            State::Unmeasured,
            "nobody measures shape.corner_radius",
        ),
        (
            "cdsq.web.signature",
            State::Unmeasured,
            "Question for a person",
        ),
    ] {
        let c = of(id);
        assert_eq!(c.state, state, "{id}");
        assert!(
            c.reason.as_deref().is_some_and(|r| r.contains(why)),
            "{c:?}"
        );
    }
    // The example is what was wanted, so whoever is asked can see it.
    assert_eq!(
        of("cdsq.look.ground").wanted.as_ref().expect("wanted")["examples"][0]["id"],
        "wall"
    );
    // Ranges and lists of the real answer are ones the measures read.
    assert!(
        !report
            .checks
            .iter()
            .any(|c| c.reason.as_deref().is_some_and(|r| r.contains("can read"))),
        "{:#?}",
        report.checks
    );
    assert_eq!(report.design.expect("design").entries, json!(["invented"]));
}

/// The design the questions came from is part of what an answer is about.
#[test]
fn answers_about_another_design_count_for_nothing() {
    let mut design = real();
    design.checks.retain(|c| c.id == "cdsq.web.signature");
    design.unchecked.clear();
    let before = design.digest();
    let folder = corpus().join("good");
    let digest = Folder::read(&folder).expect("folder").digest();
    let answers = Answers::parse(
        &json!({"contract": 1, "digest": digest, "design": before, "by": {"who": "person"},
            "answers": [{"id": "cdsq.web.signature", "answer": "yes"}]})
        .to_string(),
    )
    .expect("answers");
    let state = |design: &Design| {
        let report = check(&folder, Some(design), Some(&answers), &options()).expect("runs");
        let c = report
            .checks
            .iter()
            .find(|c| c.id == "cdsq.web.signature")
            .expect("asked")
            .clone();
        (c.state, c.reason.unwrap_or_default())
    };
    assert_eq!(state(&design).0, State::Passed);
    design.checks[0].value = Some(json!("something else"));
    assert_ne!(design.digest(), before);
    let (open, why) = state(&design);
    assert_eq!(open, State::Unmeasured);
    assert!(why.contains("another design"), "{why}");
    // A question that is gone is no mistake of the answers either.
    design.checks[0].id = "cdsq.web.other".into();
    check(&folder, Some(&design), Some(&answers), &options()).expect("runs");
}

#[test]
fn the_name_of_a_design_does_not_depend_on_the_order_of_its_checks() {
    let mut design = real();
    let before = design.digest();
    design.checks.reverse();
    assert_eq!(design.digest(), before);
}

/// What `caie` refuses is not written: the line would be lost where the lines are collected.
#[test]
fn a_line_that_breaks_the_shared_rules_is_not_made() {
    let passed = report(vec![Check::passed("cwbq.link")]);
    let itself = format!("sha256:{}", "a".repeat(64));
    for (told, commit) in [
        (placed(), "0.1.0"),
        (
            Told {
                previous: Some(itself),
                ..placed()
            },
            COMMIT,
        ),
        (
            Told {
                request_id: Some(" r ".into()),
                ..placed()
            },
            COMMIT,
        ),
    ] {
        assert!(judged(&passed, None, &told, commit).is_err(), "{told:?}");
    }
}

/// Nothing passed and nothing open: still no verdict, and `void` needs its reason.
#[test]
fn a_void_line_always_says_why() {
    let v = line(vec![Check::unmeasured("cdsq.a", "b")], None, placed());
    assert_eq!(v["result"], "void");
    assert_eq!(v["reasons"], json!([{"code": "unproven", "cause": "ours"}]));
}
