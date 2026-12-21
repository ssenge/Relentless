//! The parts of the report that are ALSO published live, in `state.json`, so `rlt status --json` can
//! show them mid-run without re-verifying: the stop detectors, each ratcheted evaluator's reference, and
//! a wait the loop is sitting in.
//!
//! They are computed from the engine's in-memory attempt state at every publish — never re-read from
//! `attempt.json` or `evaluations.jsonl` — so the live view and the final report say the same thing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::core::ratchet::{Direction, Attempt};
use crate::state::EvaluatorView;

/// The stop detectors as they stand: the attempt's own history plus the `stalled` evaluator's last word.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detectors {
    /// the last evaluation of an evaluator named `stalled`, if the run-set has one and it has run; `null`
    /// otherwise. Unlike the rest, `stalled` is a EVALUATOR (it reads `evaluations.jsonl`), not an attempt term.
    pub stalled: Option<bool>,
    /// A→B→A over the unmet DoD-set within `sequence.oscillation_window`.
    pub oscillating: bool,
    /// sessions the regression policy rolled back, this run.
    pub rollbacks: u32,
    /// rollbacks since the last kept attempt.
    pub consecutive_rollbacks: u32,
    /// the most recent verified attempt regressed a ratchet.
    pub ratchet_regressed: bool,
}

/// A ratcheted evaluator's ratchet: what it is held to now, and the rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RatchetView {
    /// the value at the last KEPT attempt (or the seed / baseline before the first keep). `null` until
    /// one exists — in a program's run, before the evaluator's first pre-atom evaluation.
    pub reference: Option<f64>,
    pub direction: Direction,
    pub tolerance: f64,
    pub tolerance_pct: Option<f64>,
}

/// The detectors, from the attempt's in-memory state and the published scoreboard.
pub fn detectors(attempt: &Attempt, evaluators: &[EvaluatorView]) -> Detectors {
    Detectors {
        stalled: evaluators.iter().find(|j| j.name == "stalled" && j.verified).map(|j| j.met),
        oscillating: attempt.oscillating(),
        rollbacks: attempt.state.rollbacks,
        consecutive_rollbacks: attempt.state.consecutive_rollbacks,
        ratchet_regressed: attempt.state.ratchet_regressed(),
    }
}

/// Every ratcheted evaluator's ratchet, by name.
pub fn ratchets(attempt: &Attempt) -> BTreeMap<String, RatchetView> {
    attempt.specs
        .iter()
        .map(|(name, spec)| {
            let view = RatchetView {
                reference: attempt.state.reference(name),
                direction: spec.direction,
                tolerance: spec.tolerance,
                tolerance_pct: spec.tolerance_pct,
            };
            (name.clone(), view)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ratchet::{AttemptDecision, Ratchet};

    /// The attempt's counters and the `stalled` evaluator's evaluation land in one place; a `stalled` evaluator
    /// that has not run yet (or does not exist) is `null`, not `false`.
    #[test]
    fn detectors_read_the_attempt_and_the_stalled_evaluator() {
        let mut attempt = Attempt::default();
        attempt.record(AttemptDecision::RolledBack, &[], &[], vec![]);
        attempt.record(AttemptDecision::RolledBack, &[], &[], vec![]);
        let stalled = |verified, met| EvaluatorView { name: "stalled".into(), verified, met, ..Default::default() };

        let d = detectors(&attempt, &[stalled(true, true)]);
        assert_eq!((d.rollbacks, d.consecutive_rollbacks, d.stalled), (2, 2, Some(true)));
        assert!(!d.oscillating && !d.ratchet_regressed);
        assert_eq!(detectors(&attempt, &[stalled(true, false)]).stalled, Some(false), "ran, not stalled");
        assert_eq!(detectors(&attempt, &[stalled(false, false)]).stalled, None, "not run yet");
        assert_eq!(detectors(&attempt, &[]).stalled, None, "no stalled evaluator in the run-set");
    }

    /// A seeded ratchet shows its seed as the reference; an unseeded one has none until measured.
    #[test]
    fn ratchets_show_the_reference_and_the_rule() {
        let mut specs = BTreeMap::new();
        specs.insert("cc".to_string(), Ratchet::down(0.5).baseline(12.0));
        specs.insert("cov".to_string(), Ratchet::up(0.0).tolerance_pct(1.0));
        let r = ratchets(&Attempt::new(specs, 4));
        assert_eq!(r["cc"], RatchetView { reference: Some(12.0), direction: Direction::Down, tolerance: 0.5, tolerance_pct: None });
        assert_eq!((r["cov"].reference, r["cov"].tolerance_pct), (None, Some(1.0)));
    }
}
