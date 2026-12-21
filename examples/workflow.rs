//! SAMPLE — a multi-stage workflow in Rust, direct style.
//!
//! ✅ **THIS COMPILES** (`cargo build --example workflow`): every call below is the real one. It is not meant to be RUN
//! as-is — it names evaluator files and a project that do not exist here.
//!
//! What it shows:
//!   1. NO NODE MODEL. The flow is `for` / `if` / `break` / labeled `continue`; an atom is a `Workflow` (`task(..)`)
//!      and `.run()?` runs it. Every atom is an attempt of its own: kept when it is met and nothing regressed.
//!   2. EVALUATORS BY NAME, asked in direct style: `evaluator("tests_pass").met()?`, `evaluator("survey_good").value()?`.
//!      They are memoized per atom, so `&&` short-circuits: the slow load test never runs on a red build.
//!   3. RUN SETTINGS on an explicit run: ceilings and the regression policy, made current with `.enter()`; its
//!      `info`/`ask`/`log`/`pos` say what happens.
//!
//! NARRATIVE: add rate limiting to a public HTTP API. Nobody has decided how yet.
//!   discover → design → build → harden → ship, up to 20 cycles.
//!
//!   ./workflow                      # cwd, 20 cycles
//!   ./workflow /tmp/proj 2          # argv:  <dir> [cycles]
//!   RLT_SAMPLE_DIR=… RLT_SAMPLE_CYCLES=2 ./workflow      # or env, for a launcher that has no argv

use relentless::prelude::*;

#[relentless::main]
fn main() -> Outcome {
    let dir = arg(1, "RLT_SAMPLE_DIR").unwrap_or_else(|| ".".to_string());
    let cycles = arg(2, "RLT_SAMPLE_CYCLES").and_then(|s| s.parse().ok()).unwrap_or(20);
    let resume = arg(3, "RLT_SAMPLE_RESUME").is_some();
    let rlt = Relentless::open_with(dir, Opts { resume })?
        .limits(Limits { tokens: Some(40_000_000), cost: None, sessions: Some(400), wall_time: Some(12.0 * 3600.0), work_time: None })
        .on_regression(OnRegression::Annotate)
        .enter();
    drive(&rlt, cycles)
}

/// Argument `n`, else the environment variable `var`.
fn arg(n: usize, var: &str) -> Option<String> {
    std::env::args().nth(n).or_else(|| std::env::var(var).ok()).filter(|s| !s.is_empty())
}

/// The model the environment variable `var` names, else `default`.
fn model(default: &str, var: &str) -> String {
    std::env::var(var).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| default.to_string())
}

/// An atom that reads and writes prose: it never touches source.
fn reading(name: &str, prompt: &str) -> Workflow {
    task(prompt).id(name).worker(Role::agent("claude").effort("high")).isolation(Isolation::Sandbox)
        .readonly(["src/", "tests/", "rlt/evaluators/"])
}

/// An atom that touches real source, its tests and evaluators read-only, on `model`.
fn sandboxed(name: &str, model: &str, prompt: &str) -> Workflow {
    task(prompt).id(name).worker(Role::agent("claude").model(model)).isolation(Isolation::Sandbox)
        .readonly(["tests/", "rlt/evaluators/"])
}

fn drive(rlt: &Relentless, cycles: usize) -> Outcome {
    let survey = reading("survey", "Survey rate-limiting approaches (token bucket, sliding window, GCRA). Cite sources. \
                                    Write the comparison to rlt/state/wiki/survey.md.");
    let spec = task("Turn rlt/state/wiki/survey.md into an implementable spec at rlt/state/wiki/spec.md. Assume the survey is \
                      incomplete; say what it missed.")
        .id("spec").worker(Role::agent("claude").model(&model("claude-sonnet-5", "RLT_SAMPLE_REVIEW_MODEL")))
        .isolation(Isolation::Sandbox);
    let implement = sandboxed("implement", &model("claude-opus-4-8[1m]", "RLT_SAMPLE_HEAVY_MODEL"),
                              "Implement rlt/state/wiki/spec.md. Add tests alongside.")
        .writable("tests/");
    let fix = sandboxed("fix", &model("claude-sonnet-5", "RLT_SAMPLE_GRIND_MODEL"),   // a cheaper model for the grind
                        "Make the failing tests and lints pass. Do not delete tests.");
    let harden = sandboxed("harden", &model("claude-opus-4-8[1m]", "RLT_SAMPLE_HEAVY_MODEL"),
                           "Review the rate limiter for abuse: clock skew, distributed counters, burst handling. Fix what you find.");
    let document = task("Document the rate limiter in docs/ and write a release note.").id("document");

    // by name: rlt/evaluators/<name>.sh or .md; the load test needs more than the run-level 300 s
    let spec_sound = evaluator("spec_sound");
    let (builds, lint, tests) = (evaluator("builds"), evaluator("lint_clean"), evaluator("tests_pass"));
    let load = evaluator("load_ok").timeout(45 * 60);
    // a Rust closure as an evaluator: what the benchmark left in the evaluator's scratch
    let p99 = Evaluator::native("p99_ok", |c| {
        let ms = std::fs::read_to_string(c.scratch().join("bench.json")).ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["p99_ms"].as_f64())
            .unwrap_or(f64::MAX);
        Evaluation::binary(ms <= 5.0).with_value(ms).with_rationale(format!("p99 {ms}ms"))
    });

    let cycle = rlt.pos("cycle", cycles as u64);
    'cycle: for c in 1..=cycles {
        cycle.update(c as u64);
        rlt.check_limits()?;   // ceilings are opt-in: this is where they fire

        // DISCOVER: a survey until it is good enough, at most three
        match survey.clone().until(evaluator("survey_good").at_least(85)).max(3).run() {
            Err(Fatal::Unmet(_)) => {
                rlt.ask("3 surveys and still thin. Any prior art you want me to start from?");
                continue 'cycle;
            }
            other => other?,
        }

        // DESIGN
        spec.run()?;
        if !spec_sound.met()? {
            rlt.info("spec rejected — starting over next cycle");
            continue 'cycle;
        }

        // BUILD: the first cut, then the grind until the tests and the lint are green
        implement.run()?;
        if !builds.met()? {
            rlt.info("implementation does not compile — starting over next cycle");
            continue 'cycle;
        }
        for _ in 0..8 {
            fix.run()?;
            if tests.met()? && lint.met()? {
                break;
            }
        }
        if !tests.met()? {
            rlt.ask(&format!("build did not converge in cycle {c} — worth a different approach?"));
            continue 'cycle;
        }

        // HARDEN: the slow checks only on a green build (`&&` short-circuits)
        harden.run()?;
        if !(tests.met()? && load.met()? && p99.met()?) {
            rlt.ask("performance attempt failed — ship anyway, or keep tuning?");
            continue 'cycle;
        }

        // SHIP: a human approves the release
        gate("rate limiter is green and ready to tag. Approve the release?").run()?;
        document.run()?;
        std::fs::write("rlt/state/RELEASE_NOTES.md", rlt.summary())?;
        rlt.log("shipped");
    }
    Ok(())
}
