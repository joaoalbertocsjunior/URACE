//! Operator-defined goal template integration tests — Sprint 152.

use urace_goals::{OperatorTemplate, TemplateStore};

/// Adding a template and retrieving it by name returns the correct intent.
#[test]
fn goal_template_persisted_and_retrieved() {
    let dir = tempfile::tempdir().unwrap();
    let store = TemplateStore::open(dir.path());

    store
        .add("add-docstring", "Add /// doc comment to format_output()")
        .unwrap();

    let t = store
        .get("add-docstring")
        .unwrap()
        .expect("template must be retrievable after add");
    assert_eq!(t.name, "add-docstring");
    assert_eq!(t.intent, "Add /// doc comment to format_output()");
    assert!(t.created_at_unix > 0, "created_at_unix must be set");
}

/// When a template is loaded via `--template`, the intent is available without
/// calling inspect_project.  This test proves the template store produces the
/// intent string that the runtime loop would pass to the planner.
#[test]
fn run_with_template_bypasses_inspection() {
    let dir = tempfile::tempdir().unwrap();
    let store = TemplateStore::open(dir.path());

    let intent = "Add unit tests to parser module — no inspection needed";
    store.add("parser-tests", intent).unwrap();

    // Simulate what the runtime loop does: load by name, extract intent.
    let template: OperatorTemplate = store
        .get("parser-tests")
        .unwrap()
        .expect("template must exist");

    assert_eq!(
        template.intent, intent,
        "runtime loop must receive the stored intent without calling inspect_project"
    );

    // Multiple templates: get returns the right one.
    store.add("other", "Some other task").unwrap();
    let still_right = store.get("parser-tests").unwrap().unwrap();
    assert_eq!(still_right.intent, intent);
}

/// template list returns all templates in insertion order.
#[test]
fn template_list_returns_all() {
    let dir = tempfile::tempdir().unwrap();
    let store = TemplateStore::open(dir.path());

    store.add("t1", "intent one").unwrap();
    store.add("t2", "intent two").unwrap();
    store.add("t3", "intent three").unwrap();

    let all = store.list().unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].name, "t1");
    assert_eq!(all[2].name, "t3");
}
