//! `rlt observed`: what the observe-only evaluators of a project said, run after run: how often each was asked, how often it would
//! have blocked, and the latest reason. The numbers to calibrate a new evaluator by before it is enforced.

use crate::core::evaluations::EvaluationRecord;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// One observe-only evaluator's record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tally {
    pub evaluator: String,
    /// evaluations recorded for it (an attempt, a baseline)
    pub asked: u32,
    /// of those, the ones that would have blocked
    pub would_have_blocked: u32,
    /// of those, the ones where an evaluator that yields had given way (`yield_after`): they decided nothing
    pub yielded: u32,
    /// its latest reason for blocking, if it ever would have
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
}

/// The tally of every observe-only evaluator in `dir`'s `evaluations.jsonl`, by name; a project that never observed has none.
pub fn tally(dir: &Path) -> Vec<Tally> {
    let text = std::fs::read_to_string(crate::paths::evaluations_jsonl(dir)).unwrap_or_default();
    let rows = text.lines().filter_map(|l| serde_json::from_str::<EvaluationRecord>(l).ok());
    count(rows)
}

/// [`tally`] over rows.
fn count(rows: impl Iterator<Item = EvaluationRecord>) -> Vec<Tally> {
    let mut by: BTreeMap<String, Tally> = BTreeMap::new();
    for r in rows.filter(|r| r.observed.is_some()) {
        let t = by.entry(r.evaluator.clone()).or_insert_with(|| Tally { evaluator: r.evaluator.clone(), asked: 0, would_have_blocked: 0, yielded: 0, last_reason: None });
        t.asked += 1;
        t.yielded += u32::from(r.rationale.starts_with("yielded "));
        if r.observed == Some(false) {
            t.would_have_blocked += 1;
            t.last_reason = Some(r.rationale.trim_start_matches("observed only, ").trim_start_matches("NOT met: ").trim_start_matches("could not run: ").to_string());
        }
    }
    by.into_values().collect()
}

/// The tally as a table, or why there is none.
pub fn render(tallies: &[Tally]) -> String {
    if tallies.is_empty() {
        return "no observe-only evaluator has been recorded here (mark one `observe: true`)\n".to_string();
    }
    let mut out = String::from("observe-only evaluators: how often each would have blocked\n\n");
    for t in tallies {
        let pct = 100.0 * f64::from(t.would_have_blocked) / f64::from(t.asked.max(1));
        out.push_str(&format!("  {:<24} would have blocked {} of {} ({pct:.0}%)\n", t.evaluator, t.would_have_blocked, t.asked));
        if t.yielded > 0 {
            out.push_str(&format!("  {:<24} yielded {} time(s): it gave way after its limit and decided nothing\n", "", t.yielded));
        }
        if let Some(r) = &t.last_reason {
            out.push_str(&format!("  {:<24} latest: {}\n", "", crate::util::truncate(r, 160)));
        }
    }
    out.push_str("\nLook at the work it flagged: if it was in fact bad, enforce the evaluator (remove `observe`); if it was fine, fix the evaluator first.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::evaluations::Outcome;

    fn row(evaluator: &str, observed: Option<bool>, why: &str) -> EvaluationRecord {
        EvaluationRecord {
            session: Some(1), step: "s".into(), evaluator: evaluator.into(), met: true, value: None, max: None, target: 1.0, error: None,
            rationale: why.into(), evidence: vec![], evidence_saved: vec![], evidence_skipped: vec![], outcome: Outcome::Merged, ratchet: None,
            vacuous: observed.is_some(), observed, ts: 0,
        }
    }

    /// Each observed evaluator is counted by name, with its latest reason; evaluators that were not observed are left out.
    #[test]
    fn the_tally_counts_what_each_observed_evaluator_would_have_done() {
        let rows = vec![
            row("lint", Some(false), "observed only, NOT met: 3 findings"),
            row("tests", None, "ok"),
            row("lint", Some(true), "observed only, met: clean"),
            row("lint", Some(false), "observed only, NOT met: 1 finding"),
            row("size", Some(true), "observed only, met: ok"),
        ];
        let t = count(rows.into_iter());
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].evaluator.as_str(), t[0].asked, t[0].would_have_blocked, t[0].last_reason.as_deref()), ("lint", 3, 2, Some("1 finding")));
        assert_eq!((t[1].evaluator.as_str(), t[1].would_have_blocked), ("size", 0));
        let text = render(&t);
        assert!(text.contains("lint") && text.contains("would have blocked 2 of 3 (67%)") && text.contains("latest: 1 finding"), "{text}");
        assert!(render(&[]).contains("no observe-only evaluator"));
    }

    /// An evaluator that yielded is counted as one that would have blocked, and says that it gave way.
    #[test]
    fn a_yielded_evaluation_is_counted_beside_the_observed_ones() {
        let rows = vec![
            row("attempt", None, "3 findings"),
            row("attempt", Some(false), "yielded after 1, NOT met: 3 findings"),
            row("attempt", Some(false), "yielded at the same failure, NOT met: 2 findings"),
        ];
        let t = count(rows.into_iter());
        assert_eq!((t[0].asked, t[0].would_have_blocked, t[0].yielded), (2, 2, 2));
        assert!(render(&t).contains("yielded 2 time(s)"), "{}", render(&t));
    }
}
