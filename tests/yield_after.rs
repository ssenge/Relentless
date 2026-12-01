//! A verifier that yields: it decides its step for its first `yield_after` unmet verdicts, then its unmet verdict reads like an
//! observe-only one (met, vacuous, with what it really said), and its shortfall is kept for the humans until a verdict is met.

use relentless::core::model::{Verdict, Verifier, YieldAfter};
use relentless::core::verifier::counted;

fn unmet() -> Verdict {
    Verdict::binary(false).with_value(3.0).with_rationale("3 findings")
}

/// An unmet verdict with `n` findings: a repair that moves the count is progress, one that doesn't is not.
fn findings(n: u32) -> Verdict {
    Verdict::binary(false).with_value(f64::from(n)).with_rationale(format!("{n} findings"))
}

/// While each repair moves the count it decides the first `n` unmet verdicts as they are, then gives way: met and vacuous,
/// `observed` says what it really said.
#[test]
fn a_verifier_decides_n_unmet_verdicts_then_yields() {
    let v = Verifier::native("gate", |_| unmet()).yield_after(2);
    for n in [9, 7] {
        let seen = counted(&v, findings(n));
        assert!(!seen.met && seen.observed.is_none(), "still decides: {seen:?}");
    }
    let seen = counted(&v, findings(5));
    assert!(seen.met && seen.vacuous && seen.error.is_none());
    assert_eq!((seen.observed, seen.value), (Some(false), Some(5.0)));
    assert_eq!(seen.rationale, "yielded after 2, NOT met: 5 findings");
    assert_eq!(v.yield_after.as_ref().unwrap().pending().as_deref(), Some("yielded after 2, NOT met: 5 findings"));
}

/// A repair that changed nothing is where the step would be stopped for the same failure: the verifier gives way there.
#[test]
fn an_unmet_verdict_that_repeats_yields_at_once() {
    let v = Verifier::native("gate", |_| unmet()).yield_after(5);
    assert!(!counted(&v, unmet()).met, "the first decides");
    let seen = counted(&v, unmet());
    assert!(seen.met && seen.observed == Some(false), "{seen:?}");
    assert_eq!(seen.rationale, "yielded at the same failure, NOT met: 3 findings");
    assert!(counted(&v, findings(2)).met, "once it has yielded it stays out of the way");
}

/// A met verdict clears the shortfall, and a verifier that could not run counts as unmet (a broken gate never blocks either).
#[test]
fn a_met_verdict_clears_the_shortfall_and_a_broken_run_counts_as_unmet() {
    let v = Verifier::native("gate", |_| unmet()).yield_after(1);
    assert!(!counted(&v, Verdict::failed("no such tool")).met, "the first decides");
    let seen = counted(&v, Verdict::failed("another error"));
    assert!(seen.met && seen.rationale.starts_with("yielded after 1, could not run: "), "{}", seen.rationale);
    assert!(v.yield_after.as_ref().unwrap().pending().is_some());
    let clean = counted(&v, Verdict::binary(true));
    assert!(clean.met && clean.observed.is_none());
    assert!(v.yield_after.as_ref().unwrap().pending().is_none(), "met again: no shortfall");
}

/// Every clone of a verifier shares the count (a step's repair rounds and tiers hold clones): one count per step run.
#[test]
fn the_clones_of_a_verifier_share_its_count() {
    let v = Verifier::native("gate", |_| unmet()).yield_after(2);
    let other = v.clone();
    assert!(!counted(&v, findings(9)).met);
    assert!(!counted(&other, findings(8)).met);
    assert!(counted(&v, findings(7)).met, "the third unmet verdict, over both clones, yields");
    assert_eq!(other.yield_after.as_ref().unwrap().pending(), v.yield_after.as_ref().unwrap().pending());
}

/// Without `yield_after` nothing changes, and an observe-only verifier stays observe-only.
#[test]
fn a_verifier_that_does_not_yield_counts_as_it_did() {
    let plain = Verifier::native("gate", |_| unmet());
    assert!(!counted(&plain, unmet()).met);
    assert!(YieldAfter::new(3).pending().is_none());
}

/// A process file's check carries `yield_after` in each of its shapes, and the verifier it makes yields.
#[test]
fn a_process_check_can_yield() {
    use relentless::workflow::process::format::Step as ProcessStep;
    let step: ProcessStep = serde_yaml::from_str(
        "{ id: s, name: S, kind: agent, verifiers: [{ run: x.sh, yield_after: 3 }, { verifier: t, yield_after: 1 }, y.sh] }",
    )
    .unwrap();
    let marks: Vec<_> = step.checks.iter().map(|c| c.yield_after()).collect();
    assert_eq!(marks, [Some(3), Some(1), None]);
    let made = step.checks[0].marked(Verifier::native("x", |_| unmet()));
    assert_eq!(made.yield_after.map(|y| y.limit), Some(3));
}

/// `rlt process --check` refuses a yield that would never decide, and one that is also observe-only.
#[test]
fn rlt_process_check_refuses_what_a_yield_cannot_be() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("process.yaml");
    std::fs::write(
        &file,
        "version: 1\nphases:\n- id: p\n  name: P\n  steps:\n  - id: a\n    name: A\n    kind: agent\n    verifiers: [{ run: x.sh, yield_after: 0 }, { run: y.sh, observe: true, yield_after: 2 }, { run: z.sh, yield_after: 2 }]\n",
    )
    .unwrap();
    let found = relentless::workflow::process::check::check(&file);
    assert!(found.iter().any(|f| f.contains("`yield_after: 0` would never decide")), "{found:#?}");
    assert!(found.iter().any(|f| f.contains("observe-only or yields, not both")), "{found:#?}");
    assert_eq!(found.iter().filter(|f| f.contains("yield")).count(), 2, "the third check is fine: {found:#?}");
}

/// An exam step has no open points of its own: `rlt process --check` refuses a yield among its checks.
#[test]
fn rlt_process_check_refuses_a_yield_on_an_exam_step() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("process.yaml");
    std::fs::write(
        &file,
        "version: 1\nphases:\n- id: p\n  name: P\n  steps:\n  - id: e\n    name: E\n    kind: exam\n    examinee: { prompt: p.md }\n    answers: a.sh\n    grader: g.md\n    repairer: { prompt: r.md }\n    verifiers: [{ run: y.sh, yield_after: 2 }]\n",
    )
    .unwrap();
    let found = relentless::workflow::process::check::check(&file);
    assert!(found.iter().any(|f| f.contains("`yield_after` is for an agent step's checks")), "{found:#?}");
}
