//! SAMPLE — "Recursively Self-Improving Software": a workflow in which rlt improves **rlt**.
//!
//! ✅ **THIS COMPILES.** It is a cargo example (`cargo build --example selfimprove`). Like its
//! sibling `examples/workflow.rs` it is not meant to be RUN as-is — the evaluator files it names are
//! illustrative — but every call and type below is compiler-checked against the shipped API.
//!
//! Flow is `for`/`if`/`continue`; an atom is a `Workflow` (`task(..)`), run with `.run()?`, an attempt of its own.
//!
//! NOT HYPOTHETICAL. rlt's `isolation: container` tier was built by rlt driving its own source in a
//! real overnight run. Every hazard in the table at the bottom was actually present.
//!
//! ── WHY THIS SAMPLE IS THE ARGUMENT FOR DELETING `attempt:` ─────────────────────────────────────
//! rlt's own evaluation chain is the canonical attempting case, and the numbers are brutal:
//!
//!     cargo build          ~5s        }
//!     clippy -D warnings   ~15s       }  the cheap chain — ~80 seconds
//!     cargo test           ~60s       }
//!     scripts/e2e.sh       ~10 MINUTES   the suite you cannot afford to run per atom
//!
//! A 60-atom run that evaluators everything after every atom spends TEN HOURS in the e2e suite alone.
//! The old design bought that back with an `attempt:` field on the evaluator. There is no `attempt:` field
//! any more — ANYWHERE, since the 2026-08-04 owner simplification cut it from YAML too: evaluators are
//! LAZY and memoized per atom, so `&&` in the flow short-circuits and the e2e is simply never
//! reached on the ~55 atoms where the build is red. Same saving, no mechanism — see EVALUATE below.
//! This loop is the evidence for the whole ruling, and it cuts both ways: it is also why a chain
//! like this one belongs on the Rust path. Expressed in YAML, `e2e` would run after every atom.
//!
//! ── THE GENERATION BOUNDARY, STATED UP FRONT ─────────────────────────────────────────────────
//! **The running binary is the PREVIOUS generation.** rlt cannot hot-swap itself mid-run: the
//! process executing this loop was compiled before the worker's changes existed. Improvements land
//! for the NEXT run; the final act is merge + tag, never restart-myself.
//!
//! That is a FEATURE, not an implementation gap. A loop that rebuilt and re-exec'd itself would be
//! verifying its new self with its new evaluators under its new attempt — and if any of those three were
//! broken by the change, nothing would be left to notice. The boundary is what keeps the previous
//! generation's guardrails in force over the next one. It applies to evaluators too: the evaluator written by
//! the `author_evaluator` atom in LAND does not grade this run. Do not "fix" this.

use relentless::prelude::*;

/// The ENTRY POINT ONLY — where to run and how many generations; the sample itself is [`drive`], so a harness can run
/// THIS driver against a scratch project (`scripts/samples_real.sh`).
///
///   ./selfimprove                   # cwd, 12 generations
///   ./selfimprove /tmp/proj 2       # argv:  <dir> [cycles]
///   RLT_SAMPLE_DIR=… RLT_SAMPLE_CYCLES=2 ./selfimprove    # or env
#[relentless::main]
fn main() -> Outcome {
    let dir = arg(1, "RLT_SAMPLE_DIR").unwrap_or_else(|| ".".to_string());
    let cycles = arg(2, "RLT_SAMPLE_CYCLES").and_then(|s| s.parse().ok()).unwrap_or(12);
    let resume = arg(3, "RLT_SAMPLE_RESUME").is_some();
    let rlt = Relentless::open_with(dir, Opts { resume })?
        .limits(Limits { tokens: Some(60_000_000), cost: None, sessions: Some(300), wall_time: Some(10.0 * 3600.0), work_time: None })
        .on_regression(OnRegression::Rollback)   // self-improvement: a regression must not land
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

/// An atom that edits rlt's OWN source on `model`: its tests and evaluators read-only. ⚠ `readonly` binds only under
/// `sandbox`/`container`, so the tier is not optional here.
fn sandboxed(name: &str, model: &str, prompt: &str) -> Workflow {
    task(prompt).id(name).worker(Role::agent("claude").model(model)).isolation(Isolation::Sandbox)
        .readonly(["tests/", "rlt/evaluators/"])
}

fn drive(rlt: &Relentless, cycles: usize) -> Outcome {
    let (review, heavy, grind) = (model("claude-sonnet-5", "RLT_SAMPLE_REVIEW_MODEL"),
                                  model("claude-opus-4-8[1m]", "RLT_SAMPLE_HEAVY_MODEL"),
                                  model("claude-sonnet-5", "RLT_SAMPLE_GRIND_MODEL"));
    let select = task("Read internal/ROADMAP.md and rlt/private/LOG.md. Pick the single highest-value unstarted item \
                        completable in one overnight run. Write the choice and your reasoning to rlt/state/wiki/next.md. \
                        Do NOT edit source.")
        .id("select").worker(Role::agent("claude").effort("high")).isolation(Isolation::Sandbox)
        .readonly(["src/", "tests/", "rlt/evaluators/"]);
    let design = task("Turn rlt/state/wiki/next.md into an implementation contract another session will build from without \
                        your context. Ground every claim in code anchors you have read.")
        .id("design").worker(Role::agent("claude").model(&review).effort("high"));
    let implement = sandboxed("implement", &heavy, "Implement the contract in the design doc. Add tests alongside.")
        .writable("tests/");   // it SHOULD add tests; `rlt/evaluators/` stays denied
    let repair = sandboxed("repair", &grind, "Make the failing tests and lints pass. Do not delete or ignore tests.");
    let author_evaluator = sandboxed("author_evaluator", &grind,
                                     "Write an evaluator under rlt/evaluators/ that fails if this feature regresses. Exit 0 = met. \
                                      Do not touch src/.")
        .readonly("src/").writable("rlt/evaluators/");
    let reconsider = task("Assume the current approach is wrong. Name 2-3 alternatives and pick one.")
        .id("reconsider").worker(Role::agent("claude").model(&review));
    let land = task("Mark the item done in internal/ROADMAP.md, write a release note, tag the build.").id("land");

    // EVALUATE — cheapest first: `&&` short-circuits, so the ~10-minute e2e never runs on a red build
    let (builds, lint, tests) = (evaluator("build_ok"), evaluator("lint_clean"), evaluator("cargo_test"));
    let e2e = evaluator("e2e").timeout(20 * 60);   // the run-level 300 s default would kill it
    // the test count must not fall: a native evaluator over the last evaluation of `cargo_test`
    let counted = tests.clone();
    let no_shrink = Evaluator::native("no_shrink", move |c| {
        let Some(now) = c.value(&counted) else {
            return Evaluation::binary(true).with_rationale("cargo_test not consulted this atom");
        };
        let prev = c.previous(&counted).and_then(|v| v.value()).unwrap_or(now);
        Evaluation::binary(now >= prev).with_value(now).with_rationale(if now >= prev {
            format!("{now} tests (was {prev})")
        } else {
            format!("session {}: TEST COUNT FELL {prev} → {now} — a test was deleted or disabled", c.session())
        })
    });

    let cycle = rlt.pos("cycle", cycles as u64);
    'cycle: for c in 1..=cycles {
        cycle.update(c as u64);
        rlt.check_limits()?;

        // SELECT and DESIGN: three drafts at most, graded by the ruler
        select.run()?;
        match design.clone().until(evaluator("design_sound").at_least(85)).max(3).run() {
            Err(Fatal::Unmet(_)) => {
                rlt.info("3 drafts and still vague — picking a different roadmap item next cycle");
                continue 'cycle;
            }
            other => other?,
        }

        // IMPLEMENT, then the grind: a different approach after two laps without progress
        implement.run()?;
        if !builds.met()? {
            rlt.info("first cut does not compile — starting over next cycle");
            continue 'cycle;
        }
        let (mut flat_laps, mut last_green) = (0, 0);
        for _ in 0..15 {
            if flat_laps >= 2 {
                reconsider.run()?;
                flat_laps = 0;
            } else {
                repair.run()?;
            }
            let green = [builds.met()?, lint.met()?, tests.met()?].iter().filter(|m| **m).count();
            if green == 3 {
                break;
            }
            flat_laps = if green <= last_green { flat_laps + 1 } else { 0 };
            last_green = green;
        }
        if !(tests.met()? && lint.met()?) {
            rlt.ask(&format!("cycle {c} did not converge in 15 laps — different approach?"));
            continue 'cycle;
        }
        if !no_shrink.met()? {
            rlt.ask("the test count fell — a test was deleted or disabled");
            continue 'cycle;
        }
        if !(builds.met()? && lint.met()? && tests.met()? && e2e.met()?) {
            rlt.info("e2e red after a green cheap chain — not landable this cycle");
            continue 'cycle;
        }

        // LAND: an evaluator for the feature, a human's go, the tag. The running binary is the PREVIOUS generation.
        author_evaluator.run()?;
        gate("generation is green end-to-end. Tag it as the next rlt?").run()?;
        land.run()?;
        if !(builds.met()? && tests.met()?) {
            rlt.info("authoring the evaluator or tagging broke the tree — this generation is not landable");
        }
        rlt.log(&format!("generation {c} landed. The NEXT `rlt run` uses it; this process does not."));
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────────────────────
// THE RECURSIVE HAZARDS, AND WHAT ACTUALLY DEFENDS AGAINST EACH
//
// Only defences enforced by code at cc30d43 or by a decided design are listed. Everything in the
// "sandbox" column is unenforced under `isolation: none`, which is STILL THE DEFAULT.
//
//   HAZARD                          DEFENCE                                       BINDS
//   ─────────────────────────────── ───────────────────────────────────────────── ──────────────────
//   delete the failing test         `repair` inherits `readonly(["tests/"])` and   sandbox only
//                                   re-grants nothing — a deny, not a prompt       (design, §4b.5)
//   disable a test from inside a    `no_shrink`: the count must not fall. A        always — but it
//   file it may legitimately write  detector, cleared by a human `rlt send inject` detects, not bars
//   suborn a script evaluator into      A EVALUATOR IS CONFINED AS A EVALUATOR (§2.5): the    sandbox|container
//   met:true                        project tree is READ-ONLY to it, so it can    — SHIPPED
//                                   neither rewrite `rlt/evaluators/` nor edit the
//                                   `src/` it grades into passing. Its writes are
//                                   RELOCATED to `$RLT_EVALUATOR_SCRATCH`, so this
//                                   costs no evaluator anything. ⚠ What turns it on
//                                   is `.isolation()` on a STEP — the run's tier
//                                   is the strongest any atom declared, and the
//                                   evaluators take that, never the current atom's.
//   forge evaluations.jsonl to fake    `rlt/private/` carve-out, derived from cwd in  sandbox|container
//   progress — or a stall           `wrap()` (isolation/mod.rs:151), no knob.      — SHIPPED cc30d43
//                                   Proven by `isolation::tests::private_dir_
//                                   is_carved_out_of_the_writable_cwd`, mutated
//   `rlt send budget` to raise its  `bus/` lives under `rlt/private/`              as above, shipped
//   own token ceiling               (paths.rs:135) — the same carve-out
//   weaken src/isolation/, escape   THE GENERATION BOUNDARY: this run's            structural, always
//                                   confinement was compiled before the change
//   break the attempt or the evaluators    the generation boundary again                  structural, always
//   scope creep across 200 files    NOTHING in code. The `select` prompt asks for  unenforced — said
//                                   one-run items; the rest is review at the tag   so it is not
//                                                                                  mistaken for one
//
// THE HONEST GAP: under `isolation: none` every "sandbox only" row above is unenforced — the worker
// has the whole filesystem and no directory layout changes that. Running THIS workflow without
// `isolation: sandbox` means trusting the worker not to touch the machinery grading it. Under
// `none` the moat is a protocol boundary, not a permission one (HANDOFF §5).
//
// THE RESIDUAL WITH SANDBOX: `rlt/evaluators/` is committed by design, so that a rollback can restore a
// tampered grader — and `author_evaluator` deliberately punches a hole in the deny for exactly one
// atom. That atom is the narrowest form of the problem that still lets a self-improving loop write
// its own graders; it is not zero. `no_shrink` is not an answer to it (a native evaluator is not
// safer, it is just faster) — the answer is that the hole is one named atom wide and the diff is
// reviewed at the tag.
//
// AND IF NO ATOM IS EVER KEPT — a run where no cycle ever gets past e2e — nothing is
// merged and nothing is discarded: the sessions sit on the span branch, base is untouched, and rlt
// says so at run end with the one `git merge` that would land them. Neither silent outcome (a
// dropped overnight run, a moved `main` nobody approved) can happen.
// ─────────────────────────────────────────────────────────────────────────────────────────────
