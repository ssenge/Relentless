//! `rlt schema workflow` is checked by an INDEPENDENT validator (the `jsonschema` crate), never by rlt's own
//! walker: the claim under test is that the published schema says what the parser does.
//!
//! Two directions, both against real files: every config rlt SHIPS (the examples, and what
//! `rlt init` scaffolds for each agent) validates; and a misspelled key fails the schema AND the
//! parser, so the schema is exactly as strict as `deny_unknown_fields`.

mod common;

use common::Bounded;
use assert_cmd::cargo::CommandCargoExt;
use std::path::Path;
use std::process::Command;

/// The schema exactly as a consumer gets it: the stdout of `rlt schema workflow`.
fn published_schema() -> serde_json::Value {
    let out = Command::cargo_bin("rlt").unwrap().args(["schema", "workflow"]).output_bounded().unwrap();
    assert!(out.status.success(), "rlt schema failed: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).expect("rlt schema prints JSON")
}

fn validator() -> jsonschema::Validator {
    jsonschema::validator_for(&published_schema()).expect("rlt schema is itself a valid JSON Schema")
}

/// The validator's complaints about `yaml` (empty = valid).
fn errors(v: &jsonschema::Validator, yaml: &str) -> Vec<String> {
    let doc: serde_json::Value = serde_yaml::from_str(yaml).expect("the document is YAML");
    v.iter_errors(&doc).map(|e| format!("{} at {}", e, e.instance_path())).collect()
}

#[test]
fn the_schema_is_versioned_and_closed() {
    let s = published_schema();
    assert_eq!(s["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert!(s["$comment"].as_str().unwrap().contains(env!("CARGO_PKG_VERSION")), "the schema names the rlt that made it");
    assert_eq!(s["additionalProperties"], false);
}

/// Every config file in the repo that rlt ships for people to copy.
#[test]
fn the_shipped_examples_validate() {
    let v = validator();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in [
        "examples/workflow.yaml",
        "examples/isolated.yaml",
        "examples/hello-loop/rlt/loop.yaml",
        "examples/p-vs-np/rlt/loop.yaml",
        "examples/quality-gates/rlt/loop.yaml",
        "examples/hello/process.yaml",
        "examples/mixed-agents/process.yaml",
        "examples/parallel/process.yaml",
        "examples/parallel-steps/process.yaml",
        "examples/process/process.yaml",
        "examples/remote-session/process.yaml",
        "examples/refresh/process.yaml",
        "examples/modules/process.yaml",
        "examples/modules/greet/hello.yaml",
        "examples/modules/greet/stamp.yaml",
        "examples/modules/app/sign.yaml",
    ] {
        let text = std::fs::read_to_string(root.join(rel)).unwrap();
        let errs = errors(&v, &text);
        assert!(errs.is_empty(), "{rel} must validate against `rlt schema`:\n{}", errs.join("\n"));
    }
}

/// `plugin/scaffold/loop.yaml` is a TEMPLATE with `{{…}}` holes, so it is validated the way users
/// receive it — rendered by `rlt init`, once per agent (the three renderings differ).
#[test]
fn the_scaffold_validates_for_every_agent() {
    let v = validator();
    for agent in ["claude", "codex", "copilot"] {
        let tmp = tempfile::tempdir().unwrap();
        let out = Command::cargo_bin("rlt")
            .unwrap()
            .current_dir(tmp.path())
            .env("HOME", tmp.path())
            .args(["init", "--agent", agent])
            .output_bounded()
            .unwrap();
        assert!(out.status.success(), "init --agent {agent}: {}", String::from_utf8_lossy(&out.stderr));
        let text = std::fs::read_to_string(tmp.path().join("rlt/loop.yaml")).unwrap();
        let errs = errors(&v, &text);
        assert!(errs.is_empty(), "the {agent} scaffold must validate:\n{}", errs.join("\n"));
    }
}

/// The acceptance criterion's other half, at every depth: a misspelled key is refused by the
/// schema AND by the parser `rlt run` uses — the two must never disagree about strictness.
#[test]
fn a_misspelled_key_fails_both_the_schema_and_the_parser() {
    let v = validator();
    for bad in [
        "projet: \"p\"\n",
        "defaults: { agnet: \"claude\" }\n",
        "atoms: { w: { evaluator_model: x } }\n",
        "workflow: { until: all_goals, do: { seq: [{ tims: 2, do: w }] } }\n",
        "limits: { token: 5 }\n",
        "evaluators: { cc: { metric: { idd: \"a.b\" }, max: 1 } }\n",
        "evaluators: { q: { score: { definition: \"swe-default\", version: \"2\", name: \"x\" } } }\n",
        "context: [{ path: \"/kb\", as: \"kb\", mod: \"ro\" }]\n",
        "isolation_policy: { pass_envs: [\"X\"] }\n",
        "isolation_policy: { network: { alow: [\"x.com\"] } }\n",
    ] {
        assert!(!errors(&v, bad).is_empty(), "the schema must reject:\n{bad}");
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("loop.yaml");
        std::fs::write(&p, bad).unwrap();
        let err = relentless::core::config::RelentlessConfig::load(&p, tmp.path()).expect_err("the parser must reject it too");
        assert!(format!("{err:#}").contains("unknown field"), "{err:#}");
    }
}

/// The keys a workflow file no longer has — the project's name (its folder's), and an agent, model or effort anywhere but
/// under `roles:` — are refused by the schema and the parser alike; their `roles:` form is accepted by both.
#[test]
fn the_removed_keys_are_refused_and_roles_take_their_place() {
    let v = validator();
    for gone in [
        "project: \"p\"\n",
        "defaults: { agent: \"claude\" }\n",
        "defaults: { model: \"m\", effort: \"high\" }\n",
        "evaluator: { agent: \"claude\", model: \"m\" }\n",
        "atoms: { w: { agent: codex } }\n",
        "atoms: { w: { model: m } }\n",
    ] {
        assert!(!errors(&v, gone).is_empty(), "the schema must reject:\n{gone}");
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("loop.yaml");
        std::fs::write(&p, gone).unwrap();
        let err = relentless::core::config::RelentlessConfig::load(&p, tmp.path()).expect_err("the parser must reject it too");
        assert!(format!("{err:#}").contains("unknown field"), "{err:#}");
    }
    let roles = "roles: { worker: { agent: claude, model: m, effort: high }, ruler: { agent: claude }, other: { agent: claude } }\n\
                 atoms: { w: { role: other } }\n";
    let errs = errors(&v, roles);
    assert!(errs.is_empty(), "{}", errs.join("\n"));
    assert!(errors(&v, "roles: { file: \"tools.yaml\", names: [worker] }\n").is_empty(), "the file form");
    assert!(!errors(&v, "roles: { worker: { agent: \"claude\", modle: \"m\" } }\n").is_empty(), "a typo inside a role");
}

/// The good twin of the test above, so a schema that rejects EVERYTHING cannot pass it.
#[test]
fn a_minimal_config_validates() {
    assert!(errors(&validator(), "atoms: { w: {} }\n").is_empty());
}

/// The run-level confinement keys, each in the shape the docs show, validate.
#[test]
fn the_confinement_keys_validate() {
    let v = validator();
    let doc = "context:\n  - { path: \"~/kb\", as: \"brain\", mode: \"ro\" }\n  - { path: \"../docs\", as: \"docs\" }\n\
               evaluator: { image: \"rlt-claude\" }\n\
               isolation_policy: { network: { allow: [\"api.anthropic.com\", \"*.npmjs.org:443\"] }, pass_env: [\"NPM_TOKEN\"], credentials: [\"~/.config/gh\"] }\n";
    let errs = errors(&v, doc);
    assert!(errs.is_empty(), "{}", errs.join("\n"));
    assert!(!errors(&v, "context: [{ path: \"/kb\", as: \"kb\", mode: \"rw\" }]\n").is_empty(), "only `ro`");
    assert!(errors(&v, "isolation_policy: { network: \"open\" }\n").is_empty(), "`open` is the other form");
    assert!(!errors(&v, "isolation_policy: { network: \"closed\" }\n").is_empty());
}
