//! Where there is nothing to measure, the check passes and says so. Where there is something the
//! program cannot read, it becomes a question, and an answer never overrules a measurement.

use serde_json::{Value, json};

use cwbq::check::check;
use cwbq::design::{Answers, Design};
use cwbq::folder::Folder;
use cwbq::look::look;
use cwbq::report::{Check, Report, State};

use crate::{Temp, corpus, options};

fn design_of(ids: &[&str]) -> Design {
    let text = std::fs::read_to_string(corpus().join("design.json")).expect("design");
    let mut design = Design::parse(&text).expect("design");
    design.checks.retain(|c| ids.contains(&c.id.as_str()));
    assert_eq!(design.checks.len(), ids.len(), "{ids:?}");
    design
}

fn html(body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>T</title>\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"></head><body><main>{body}</main></body></html>"
    )
}

fn of<'a>(report: &'a Report, id: &str) -> &'a Check {
    report
        .checks
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no {id}"))
}

#[test]
fn nothing_to_measure_passes_and_says_so() {
    let ids = [
        "cdsq.web.measure",
        "cdsq.look.body-face",
        "cdsq.look.mono-face",
        "cdsq.web.whole.web.alt_text",
        "cdsq.ui.target-size",
    ];
    let t = Temp::new(&[("index.html", &html("<h1>Hello</h1>"))]);
    let design = design_of(&ids);
    let report = check(t.path(), Some(&design), None, &options()).expect("runs");
    for (id, what) in ids.iter().zip([
        "running text",
        "running text",
        "code",
        "picture",
        "pointer target",
    ]) {
        let c = of(&report, id);
        assert_eq!(c.state, State::Passed, "{c:#?}");
        let note = c.note.as_deref().unwrap_or_default();
        assert!(
            note.starts_with(&format!("nothing to measure: no {what} on this page.")),
            "{id}: {note}"
        );
    }
    // Beside a page that has it, the note names the page that has not.
    t.write(
        "index.html",
        html("<h1>Hello</h1><p><button style=\"width:44px;height:44px\">Go</button></p>"),
    );
    t.write("empty.html", html("<h1>Hello</h1>"));
    let report = check(t.path(), Some(&design), None, &options()).expect("runs");
    let note = of(&report, "cdsq.ui.target-size")
        .note
        .clone()
        .expect("a note");
    assert!(
        note.starts_with("no pointer target on empty.html."),
        "{note}"
    );
}

/// Text on a gradient: the program cannot say what lies behind it.
fn over_a_gradient() -> Temp {
    Temp::new(&[(
        "index.html",
        &html(
            "<h1>Hello</h1><p style=\"background:linear-gradient(#fff,#eee);color:#111\">Some words.</p>",
        ),
    )])
}

fn answered(t: &Temp, design: &Design, id: &str, answer: &str) -> Answers {
    let digest = Folder::read(t.path()).expect("folder").digest();
    let file = json!({"contract": 1, "digest": digest, "design": design.digest(),
        "by": {"who": "model", "maker": "m", "model": "n"},
        "answers": [{"id": id, "answer": answer}]});
    Answers::parse(&file.to_string()).expect("answers")
}

#[test]
fn what_cannot_be_read_is_asked_and_the_answer_counts() {
    const ID: &str = "cdsq.look.contrast-min";
    let t = over_a_gradient();
    let design = design_of(&[ID]);
    let report = check(t.path(), Some(&design), None, &options()).expect("runs");
    let c = of(&report, ID);
    assert_eq!(c.state, State::Unproven);
    let why = c.reason.as_deref().expect("why");
    assert!(
        why.contains("pictures or gradients")
            && why.ends_with("Question for a model or a person: Is this so: The page keeps it?"),
        "{why}"
    );

    let out = Temp::new(&[]);
    let questions = look(t.path(), &design, out.path(), &options()).expect("looked");
    let q = questions.questions.first().expect("a question");
    assert_eq!(
        (q.id.as_str(), q.ask.as_str()),
        (ID, "Is this so: The page keeps it?")
    );
    assert_eq!(q.wanted, Some(json!(4.5)));
    assert!(!q.how.is_empty() && !q.pictures.is_empty());

    for (answer, state) in [
        ("yes", State::Passed),
        ("no", State::Failed),
        ("cannot-tell", State::Unproven),
    ] {
        let answers = answered(&t, &design, ID, answer);
        let report = check(t.path(), Some(&design), Some(&answers), &options()).expect("runs");
        let c = of(&report, ID);
        assert_eq!(c.state, state, "{answer}: {c:#?}");
        let judge = serde_json::to_value(&c.judge).expect("JSON");
        assert_eq!(judge, json!({"maker": "m", "model": "n"}), "{answer}");
    }
}

#[test]
fn an_answer_never_overrules_a_measurement() {
    // Measured and kept, measured and broken, and one nobody can measure at all.
    let mut design = design_of(&["cdsq.web.content-width", "cdsq.web.whole.web.landmarks"]);
    let t = Temp::new(&[("index.html", &html("<h1>Hello</h1>"))]);
    design.checks.iter_mut().for_each(|c| {
        if c.field == "content-width" {
            c.value = Some(Value::from(200));
        }
    });
    let refused = |design: &Design, id: &str| {
        let answers = answered(&t, design, id, "yes");
        check(t.path(), Some(design), Some(&answers), &options())
            .expect_err(id)
            .detail
    };
    for id in ["cdsq.web.content-width", "cdsq.web.whole.web.landmarks"] {
        assert!(refused(&design, id).contains("cannot overrule"), "{id}");
    }
    design.checks[0].measure = "layout.not_built".into();
    let id = design.checks[0].id.clone();
    assert!(refused(&design, &id).contains("not a question"));
}
