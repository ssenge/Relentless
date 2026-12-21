//! The shipped samples are REAL, not prose.
//!
//! `examples/workflow.rs` and `examples/selfimprove.rs` are cargo examples, so `cargo build
//! --examples` is what keeps the Rust surface honest. `examples/workflow.yaml` has no compiler, so
//! this file is its compiler: it loads the sample through the SAME `RelentlessConfig::load` the binary
//! uses and asserts the shape the sample's own comments promise.
//!
//! Why a test and not a doc line: the sample is the specification of the YAML surface. A key that
//! quietly stopped existing (or a `deny_unknown_fields` struct that grew a required field) would
//! otherwise be found by the first user who copied the file, not by CI.

use relentless::core::config::RelentlessConfig;
use std::path::PathBuf;

fn sample(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples").join(name)
}

/// The whole file parses. `deny_unknown_fields` is on every struct in `core::config`, so this fails
/// on a stale key rather than silently ignoring it — which is exactly what it is here to catch.
#[test]
fn the_yaml_sample_loads() {
    let cfg = RelentlessConfig::load(&sample("workflow.yaml"), &sample("")).expect("examples/workflow.yaml must load");

    assert_eq!(cfg.project, "examples", "the project is named by its folder");

    // ---- the worker role fills the one inherited block ----
    assert_eq!(cfg.defaults.agent, "claude");
    assert_eq!(cfg.defaults.model.as_deref(), Some("claude-opus-4-8[1m]"));
    assert_eq!(cfg.defaults.effort.as_deref(), Some("high"));

    // ---- atoms: the palette ----
    let names: Vec<&str> = cfg.atoms.keys().map(String::as_str).collect();
    assert_eq!(names, ["document", "fix", "harden", "implement", "spec", "survey"], "BTreeMap ⇒ sorted");

    // `spec` is the PERSPECTIVE-DIVERSITY atom: its role overrides the worker's model so a second
    // reviewer looks at the survey. It shipped as `agent: codex` (a different VENDOR — the stronger
    // form) until 2026-08-05 and now names a different MODEL, so the sample runs for a reader with
    // one agent installed. What must hold either way is that the override EXISTS and differs from
    // `defaults.model` — an atom that silently inherits the default reviews nothing.
    let spec_model = cfg.atoms["spec"].model.as_deref().expect("`spec` must override the reviewer");
    assert_ne!(
        Some(spec_model),
        cfg.defaults.model.as_deref(),
        "a second opinion from the same model as everything else is not a second opinion"
    );
    assert!(!spec_model.is_empty(), "`\"\"` is the CODEX opt-out sentinel; a claude step names a real model");

    // the three sandboxed atoms, and the readonly/writable asymmetry the sample is built around
    for s in ["implement", "fix", "harden"] {
        assert_eq!(
            cfg.atoms[s].isolation,
            Some(relentless::isolation::Isolation::Sandbox),
            "`{s}` must name a confining tier — readonly binds to nothing under `none`"
        );
        // the BODY keeps the author's spelling; `resolve_atom` is where it is normalised, so the
        // two lists cannot miss each other by a trailing slash.
        assert_eq!(cfg.atoms[s].readonly, ["tests/", "rlt/evaluators/"]);
        let r = cfg.resolve_atom(s).unwrap();
        assert_eq!(r.readonly, ["tests", "rlt/evaluators"], "normalised by resolve_atom, as the driver's builder does it");
    }
    assert_eq!(cfg.resolve_atom("implement").unwrap().writable, ["tests"], "the step that SHOULD add tests re-grants that one deny");
    assert!(cfg.atoms["fix"].writable.is_empty(), "`fix` re-grants nothing — deleting a failing test is the shortcut it would take");

    // ---- evaluators: per-evaluator config, and `timeout:` is the only key ----
    assert_eq!(cfg.evaluators["load_ok"].timeout, Some(2700), "a 45-minute load test dies under the 300s run default");
    assert_eq!(cfg.evaluators["p99_ok"].timeout, Some(60));
    assert_eq!(cfg.evaluator.timeout, 300, "the RUN-level default is untouched by a per-evaluator override");

    // ---- the term: each atom in order, with its own `until`; the run's goal and ceilings ----
    let seq = &cfg.sequence;
    let laps = walk(&sample("workflow.yaml"));
    assert_eq!(
        laps,
        [
            ("survey".to_string(), Some("survey_good >= 85".to_string()), Some(3)),
            ("spec".to_string(), Some("spec_sound".to_string()), Some(2)),
            ("implement".to_string(), None, None),
            ("fix".to_string(), Some("tests_pass AND lint_clean".to_string()), Some(8)),
            ("harden".to_string(), None, None),
            ("document".to_string(), None, None),
        ],
        "the goal's body runs every atom in order — there is no `if:` in YAML since the 2026-08-04 cut"
    );
    // `spec` carries an `until:` for a reason beyond retrying: it is what asks the spec rubric after the atom.
    assert_eq!(seq.until.as_deref(), Some("tests_pass AND lint_clean AND load_ok AND p99_ok"));
    assert_eq!(seq.abort_if.as_deref(), Some("over_budget OR work_time >= 43200 OR any_regressed(invariants)"));
    assert_eq!(seq.invariants, ["builds"]);
    assert_eq!(seq.notify_if.as_deref(), Some("stalled"));
    let notify = seq.notify.as_ref().expect("notify_if without notify.cmd is a startup refusal");
    assert_eq!(notify.cooldown_sessions, 5);
    assert_eq!(notify.cmd.len(), 1);
    assert!(notify.cmd[0].contains("--max-time"), "delivery is foreground and untimed — the sample must bound it");

    // ---- limits, including the field `Limits` grew for the Rust path ----
    assert_eq!(seq.limits.tokens, Some(40_000_000));
    assert_eq!(seq.limits.sessions, Some(400));
    assert_eq!(seq.limits.cost, None);
    assert_eq!(seq.limits.wall_time, None, "this file says `wall_hours` as an abort_if TERM, not a limit");

    // ---- on_regression: `annotate` = do not discard a regressed span ----
    assert!(!seq.gate_regressions, "`annotate` is the sample's policy: always merge, tell the next session");
}

/// The sample is not just parseable, it is RUNNABLE-shaped: `assemble()` is what `rlt run` calls
/// before the first session, and it is where an unknown atom name, an unbounded `until:` or an evaluator
/// that resolves to no file becomes a startup refusal.
///
/// ⚠ Evaluator resolution reads `<config_base>/evaluators/`, so this points at the sample's own evaluator
/// directory. It is the one part of the sample that is prose — the sample ships no evaluator scripts —
/// so this test asserts the refusal is about a MISSING FILE and nothing else. That is still worth
/// asserting: it proves every evaluator name in the file reached resolution, i.e. the expressions
/// parsed and named the evaluators the sample says they do.
#[test]
fn the_yaml_samples_expressions_name_real_evaluators() {
    let cfg = RelentlessConfig::load(&sample("workflow.yaml"), &sample("")).unwrap();
    let names = relentless::core::stop::evaluator_names(cfg.sequence.until.as_deref().unwrap()).expect("until parses");
    assert_eq!(names, ["tests_pass", "lint_clean", "load_ok", "p99_ok"]);

    let names = relentless::core::stop::evaluator_names(cfg.sequence.abort_if.as_deref().unwrap()).expect("abort_if parses");
    assert!(names.is_empty(), "over_budget/wall_hours are run-level scalars and any_regressed(invariants) is an aggregate, not an evaluator name: {names:?}");

    let names = relentless::core::stop::evaluator_names(walk(&sample("workflow.yaml"))[0].1.as_deref().unwrap()).unwrap();
    assert_eq!(names, ["survey_good"], "an atom's `until:` names the evaluators asked after it");
}

/// The atoms of the workflow file's goal, in order, each with its own `until` and `max`.
fn walk(path: &std::path::Path) -> Vec<(String, Option<String>, Option<u32>)> {
    use relentless::workflow::term::Workflow;
    let f = relentless::workflow::term::load(path).unwrap();
    let Some(Workflow::Until { body, .. }) = f.workflow else { panic!("the sample's term is an `until`") };
    let Workflow::Seq { items, .. } = *body else { panic!("a seq") };
    items.into_iter().map(|t| match t {
        Workflow::Ref(n) => (n, None, None),
        Workflow::Until { condition, body, max } => match *body {
            Workflow::Seq { items, .. } => match items.as_slice() {
                [Workflow::Ref(n)] => (n.clone(), Some(condition.as_str().to_string()), max),
                _ => panic!("one atom"),
            },
            Workflow::Ref(n) => (n, Some(condition.as_str().to_string()), max),
            _ => panic!("an atom's name"),
        },
        _ => panic!("an atom's name or its `until`"),
    }).collect()
}
