use super::*;

/// A throwaway `rlt/` folder holding `loop.yaml` = `body` and one script evaluator per name.
fn project(body: &str, evaluators: &[&str]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("evaluators")).unwrap();
    for n in evaluators {
        std::fs::write(tmp.path().join(format!("evaluators/{n}.sh")), "#!/bin/sh\necho '{\"met\":true}'\n").unwrap();
    }
    std::fs::write(tmp.path().join("loop.yaml"), body).unwrap();
    tmp
}

fn check(body: &str, evaluators: &[&str]) -> Validation {
    let tmp = project(body, evaluators);
    validate(tmp.path(), &tmp.path().join("loop.yaml"), tmp.path())
}

fn paths(v: &Validation) -> Vec<&str> {
    v.problems.iter().map(|p| p.path.as_str()).collect()
}

#[test]
fn a_missing_config_is_one_problem_at_the_root() {
    let tmp = tempfile::tempdir().unwrap();
    let v = validate(tmp.path(), &tmp.path().join("loop.yaml"), tmp.path());
    assert_eq!(paths(&v), [""]);
    assert!(v.problems[0].message.contains("rlt init"), "{}", v.problems[0].message);
    assert!(v.cfg.is_none());
}

/// THE acceptance criterion: problems from EVERY stage, in one pass — two unknown keys (parse), an unknown agent
/// (roles), an unbounded `until:` and an evaluator with no file (assembly).
#[test]
fn every_stage_reports_in_one_pass() {
    let v = check(
        "roles: { w: { agent: robot } }\ndefaults: { agnet: claude }\nsteps: { w: { role: w, evaluator_x: 1 } }\n\
         sequence:\n  steps: [w, { step: w, until: goal }]\n  done_if: \"ghost\"\n",
        &["goal"],
    );
    let ps = paths(&v);
    for want in ["defaults.agnet", "steps.w.evaluator_x", "sequence.steps[1].until", "sequence.done_if", "roles"] {
        assert!(ps.contains(&want), "missing `{want}` in {ps:?}");
    }
    let robot = v.problems.iter().find(|p| p.path == "roles").unwrap();
    assert!(robot.message.contains("robot"), "the roles problem names the agent: {}", robot.message);
    let ghost = v.problems.iter().find(|p| p.path == "sequence.done_if").unwrap();
    assert!(ghost.message.contains("ghost"), "the evaluator problem names the evaluator: {}", ghost.message);
    assert!(v.cfg.is_some(), "unknown keys are set aside, so the later stages still ran");
    assert!(!v.report(Path::new("x")).ok);
}

/// A type error is not an unknown key: setting the unknown keys aside must still surface it — and
/// every further refused value after it, with the later stages still run on what is left.
#[test]
fn type_errors_beside_unknown_keys_are_all_reported() {
    let v = check(
        "bogus: 1\nevaluator: { timeout: \"soon\" }\nheartbeat_secs: \"often\"\nsteps: { w: {} }\nsequence: { steps: [w], done_if: \"ghost\" }\n",
        &[],
    );
    assert_eq!(&paths(&v)[..4], ["bogus", "evaluator.timeout", "heartbeat_secs", "sequence.done_if"]);
    assert!(v.problems[1].message.contains("invalid type"), "{}", v.problems[1].message);
    assert!(v.cfg.is_some(), "the refused values fall back to their defaults so checking goes on");
}

/// A refusal at a spot no key can be removed from (a missing required field) ends the parse.
#[test]
fn a_missing_required_field_ends_the_parse() {
    let v = check("context: [{ as: kb }]\n", &[]);
    assert_eq!(paths(&v), ["context[0]"]);
    assert!(v.problems[0].message.contains("missing field `path`"), "{}", v.problems[0].message);
    let v = check("bogus: 1\ncontext: [{ as: kb }]\n", &[]);
    assert_eq!(paths(&v), ["bogus", "context[0]"]);
}

#[test]
fn a_file_that_is_not_yaml_is_one_problem() {
    let v = check("project: [unclosed\n", &[]);
    assert_eq!(v.problems.len(), 1);
    assert!(v.cfg.is_none());
}

/// With no unknown key to set aside, the parse problem is serde's own startup message, located.
#[test]
fn a_lone_type_error_keeps_the_startup_message() {
    let v = check("evaluator: { timeout: \"soon\" }\n", &[]);
    assert_eq!(paths(&v), ["evaluator.timeout"]);
    assert!(v.problems[0].message.contains("at line 1"), "the startup text carries the location: {}", v.problems[0].message);
}

#[test]
fn a_removed_key_stops_the_check_with_the_migration_message() {
    let v = check("sequence: { limits: { wall_hours: 8 } }\n", &[]);
    assert_eq!(paths(&v), ["sequence.limits.wall_hours"]);
    assert!(v.problems[0].message.contains("28800"), "{}", v.problems[0].message);
    let v = check("sequence: { abort_if: \"wall_hours >= 8\" }\n", &[]);
    assert_eq!(paths(&v), ["sequence.abort_if"]);
}

#[test]
fn a_valid_config_assembles_and_reports_ok_json() {
    let v = check("summary: { enabled: false }\nsteps: { w: {} }\nsequence: { steps: [w], done_if: \"goal\" }\n", &["goal"]);
    // the agent CLI may be absent on this host; that is the ONLY problem a valid config may have.
    assert!(v.problems.iter().all(|p| p.path == "roles.worker.agent"), "{:?}", v.problems);
    assert_eq!(v.assembly.as_ref().map(|a| a.engine.evaluators.len()), Some(1));
    let json = serde_json::to_value(v.report(Path::new("rlt/loop.yaml"))).unwrap();
    assert_eq!(json["schema_version"], SCHEMA_VERSION);
    assert_eq!(json["config"], "rlt/loop.yaml");
    assert!(json["warnings"].as_array().unwrap().is_empty());
}

#[test]
fn agent_sites_name_each_agent_once_at_its_first_key() {
    let mut cfg: RelentlessConfig = serde_yaml::from_str(
        "roles: { worker: { agent: claude }, ruler: { agent: claude }, a: { agent: codex }, b: { agent: codex } }\nsteps: { a: { role: a }, b: { role: b } }\n",
    )
    .unwrap();
    assert!(cfg.apply_roles(Path::new(".")).is_empty());
    let sites = agent_sites(&cfg);
    assert_eq!(sites, [("roles.worker.agent".to_string(), "claude".to_string()), ("roles.a.agent".into(), "codex".into())]);
}

#[test]
fn remove_at_follows_keys_and_indices_and_ignores_dead_ends() {
    let mut doc: Yaml = serde_yaml::from_str("a: 1\ns: { steps: [x, { step: w, tims: 2 }] }\n").unwrap();
    assert!(remove_at(&mut doc, "s.steps[1].tims"));
    assert!(remove_at(&mut doc, "a"));
    assert!(!remove_at(&mut doc, "nope.deeper.key"));
    assert!(!remove_at(&mut doc, "s.steps[9].x"));
    assert!(!remove_at(&mut doc, ""), "the root is not a key");
    assert_eq!(doc, serde_yaml::from_str::<Yaml>("s: { steps: [x, { step: w }] }\n").unwrap());
}

#[test]
fn removed_key_path_falls_back_to_the_sequence() {
    let doc: Yaml = serde_yaml::from_str("sequence: { done_if: \"x\" }\n").unwrap();
    assert_eq!(removed_key_path(&doc), "sequence");
}
