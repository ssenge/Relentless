//! `rlt/private/evaluations.jsonl` — the durable, append-only record of every evaluation the loop
//! RESOLVES (§5.8). Safety-critical ATTEMPT state, not an audit log: the attempt's "was met" (§5.7)
//! reads it, so a failed write is a **hard error**, not a swallowed line.
//!
//! Nothing else records *when an evaluator last ran that stuck*: `state.json` is overwritten every
//! publish, `project.json` holds per-run rows with no evaluations, and `Goal.last_evaluation` is
//! `#[serde(skip)]` — RAM only, reset to `Pending` every restart. This file is the from-zero
//! build that makes "was met" durable and cross-run.
//!
//! Each line is a NEW ENVELOPE wrapping a [`Evaluation`] (which carries no `ts`/`session`/`step`),
//! stamped by the ATTEMPT with the session's final disposition. Only the **loop process** writes it
//! — `run.pid` already forbids a second loop, so there is no lock. `rlt plan` and `rlt evaluator`
//! write nothing: they are not the loop.

use crate::core::model::Evaluation;
use crate::core::ratchet::RatchetRegression;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// What the ATTEMPT decided about the session that produced an evaluation. Rows are stamped once the
/// session's fate is known (§5.8) — never at evaluator time. Only `Merged`/`Baseline` rows count as
/// "was met"; `RolledBack` describes code that did not land, `Staged` is unmerged span work,
/// `NoChanges` a session that left base exactly as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// the pre-session-1 pass against the untouched repo (§5.5.1) — the attempt's seed for session 1.
    Baseline,
    /// the session's staged merge was kept.
    Merged,
    /// a previously-met evaluator regressed → the whole session's merge was discarded.
    RolledBack,
    /// a `stage_only` span's evaluations while it is unmerged (§5.7/§5.8). Re-appended as `merged`
    /// when the span later merges; readers of "was met" and `stalled` ignore `staged` rows.
    Staged,
    /// `sequence.merge_requires_improvement` refused the merge: nothing regressed and nothing
    /// improved. The work did not land, so "was met" ignores it; `stalled` counts it as an atom in
    /// which nothing moved.
    NoImprovement,
    /// the session changed nothing git-visible: there was no merge to decide about, and its evaluations
    /// are a reading of base itself. "Was met" ignores it (nothing landed); `stalled` counts it as a
    /// atom, with its own readings — the ones the next session starts from.
    NoChanges,
}

/// One line in `evaluations.jsonl`: a [`Evaluation`] flattened into an envelope with the fields a
/// `Evaluation` has no room for — `session`, `step`, `outcome`, `ts`. Field order matches §5.8.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationRecord {
    /// the session that produced it; `None` for the baseline pass (§5.5.1).
    pub session: Option<u32>,
    /// which atom's session ran the evaluator (§5.4 atom name).
    pub step: String,
    /// the evaluator / goal id.
    pub evaluator: String,
    pub met: bool,
    /// absent (skipped) preserves "the evaluator emitted no number" vs a real measured `0` — the
    /// distinction `model::Evaluation` is careful about and `evaluations.jsonl` must keep faithfully.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    pub target: f64,
    /// set when the evaluator could not grade (§5.2). An errored row is recorded (the error text is
    /// the whole point of keeping the breakage loud) but is NEVER authoritative for "was met".
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    /// the copies rlt kept of `evidence`, project-relative
    /// (`rlt/private/evidence/<run>/<session>/<evaluator>/…`). Absent when nothing was kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_saved: Vec<String>,
    /// `<declared>: <reason>` for each `evidence` entry rlt did not keep — refused (outside the
    /// evaluator scratch and the project), missing, or over the size cap. Absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_skipped: Vec<String>,
    pub outcome: Outcome,
    /// set when the ATTEMPT held this evaluator to its ratchet and it regressed: the reference it was held
    /// to (`from`) and what it measured (`to`, absent when it errored or emitted no number). Absent
    /// on every other row, so a ledger written before the ratchet existed reads unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratchet: Option<RatchetMark>,
    /// the evaluation was met VACUOUSLY (nothing to measure). Such a row is not a reading: "was met"
    /// skips it, so a vacuous pass neither becomes the reference a later session regresses from nor
    /// hides one. Absent on every other row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vacuous: bool,
    /// the evaluator is OBSERVE-ONLY and really said this (`false`: it would have blocked). Absent on every other row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<bool>,
    /// real wall-clock epoch seconds (this is the loop process — clocks are fine here).
    pub ts: u64,
}

/// A ratchet regression on one row — see [`EvaluationRecord::ratchet`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RatchetMark {
    pub from: Option<f64>,
    pub to: Option<f64>,
}

/// The attempt's durable "was met" (§5.7): for each evaluator, whether its most recent LANDED, GRADED
/// evaluation was met. An evaluator absent from the map has no such row — it was never met, so it cannot
/// regress. Reads ONLY `merged`/`baseline` rows and ignores errored ones: a rolled-back evaluation
/// describes code that did not land, and "could not grade" (§5.2) is not "not met".
///
/// Read once per attempt — cheap for a small log; a missing/rubbish file is honestly "no history",
/// never a crash (the log does not exist on the very first baseline write).
pub fn landed_met(dir: &Path) -> HashMap<String, bool> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(crate::paths::evaluations_jsonl(dir)) else {
        return out;
    };
    for line in text.lines() {
        let Ok(r) = serde_json::from_str::<EvaluationRecord>(line) else { continue };
        // forward scan → the last matching row for an evaluator wins (the most recent).
        if r.error.is_none() && !r.vacuous && matches!(r.outcome, Outcome::Merged | Outcome::Baseline) {
            out.insert(r.evaluator, r.met);
        }
    }
    out
}

impl EvaluationRecord {
    /// The [`Evaluation`] this row wraps, without the envelope fields (`session`/`step`/`outcome`/`ts`).
    pub fn evaluation(&self) -> Evaluation {
        Evaluation {
            met: self.met,
            value: self.value,
            max: self.max,
            target: self.target,
            rationale: self.rationale.clone(),
            evidence: self.evidence.clone(),
            error: self.error.clone(),
            mixed: false,
            vacuous: self.vacuous,
            blocked_by: None,
            observed: self.observed,
        }
    }
}

/// Every recorded row for ONE evaluator, oldest first — what a native evaluator reads through
/// [`crate::core::model::EvaluatorCtx::history`] / `previous`.
///
/// `landed_only` keeps just the rows that describe work that actually LANDED and was gradeable
/// (`merged`/`baseline`, no `error`) — the identical filter [`landed_met`] applies, so a native
/// evaluator and the regression attempt agree on what "before" means by construction.
///
/// A missing or rubbish file is honestly "no history", never a crash.
pub fn rows_for(dir: &Path, evaluator: &str, landed_only: bool) -> Vec<EvaluationRecord> {
    let Ok(text) = std::fs::read_to_string(crate::paths::evaluations_jsonl(dir)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<EvaluationRecord>(l).ok())
        .filter(|r| r.evaluator == evaluator)
        .filter(|r| !landed_only || (r.error.is_none() && !r.vacuous && matches!(r.outcome, Outcome::Merged | Outcome::Baseline)))
        .collect()
}

/// Append one row per evaluation, stamped with `outcome` and `session` (`None` = baseline). `O_APPEND`
/// + **fsync per line**. Empty input is a no-op (no file is created).
///
/// A failed write is a HARD ERROR (returns `Err`): this is the attempt's own seed, and a line that
/// never reached disk is a "was met" the attempt will silently miss. This is deliberately the
/// OPPOSITE of `bus.rs::append_log`, which swallows every error and never fsyncs — correct for an
/// audit log, wrong for state the attempt reads back.
///
/// Writer is the loop process ONLY (`run.pid` guarantees a single loop → no lock needed).
pub fn append(
    dir: &Path,
    session: Option<u32>,
    step: &str,
    evaluations: &[(String, Evaluation)],
    outcome: Outcome,
) -> Result<()> {
    append_marked(dir, session, step, evaluations, outcome, &[])
}

/// [`append`], stamping each row whose evaluator is in `ratchet` with its [`RatchetMark`] — the attempt's
/// record that the evaluator regressed its ratchet, naming the old and the new value.
pub fn append_marked(
    dir: &Path,
    session: Option<u32>,
    step: &str,
    evaluations: &[(String, Evaluation)],
    outcome: Outcome,
    ratchet: &[RatchetRegression],
) -> Result<()> {
    append_full(dir, session, step, evaluations, outcome, ratchet, &HashMap::new())
}

/// [`append_marked`], also stamping each row with the evidence rlt kept for that evaluation — `kept`
/// maps an evaluator to its `(saved, skipped)` lists, as [`EvaluationRecord::evidence_saved`] states them.
pub fn append_full(
    dir: &Path,
    session: Option<u32>,
    step: &str,
    evaluations: &[(String, Evaluation)],
    outcome: Outcome,
    ratchet: &[RatchetRegression],
    kept: &HashMap<String, (Vec<String>, Vec<String>)>,
) -> Result<()> {
    use std::io::Write;
    if evaluations.is_empty() {
        return Ok(());
    }
    let path = crate::paths::evaluations_jsonl(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let ts = crate::util::now_epoch();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    for (evaluator, v) in evaluations {
        let rec = EvaluationRecord {
            session,
            step: step.to_string(),
            evaluator: evaluator.clone(),
            met: v.met,
            value: v.value,
            max: v.max,
            target: v.target,
            error: v.error.clone(),
            rationale: v.rationale.clone(),
            evidence: v.evidence.clone(),
            evidence_saved: kept.get(evaluator).map(|k| k.0.clone()).unwrap_or_default(),
            evidence_skipped: kept.get(evaluator).map(|k| k.1.clone()).unwrap_or_default(),
            outcome,
            ratchet: ratchet
                .iter()
                .find(|r| &r.evaluator == evaluator)
                .map(|r| RatchetMark { from: r.from, to: r.to }),
            vacuous: v.vacuous,
            observed: v.observed,
            ts,
        };
        let line = serde_json::to_string(&rec).context("serializing evaluation record")?;
        f.write_all(line.as_bytes())
            .and_then(|_| f.write_all(b"\n"))
            .with_context(|| format!("appending to {}", path.display()))?;
        // per-line durability: an un-fsync'd evaluation the attempt can't read back is worse than a
        // crash — it silently changes the decision. (bus.rs does the opposite; §5.8 says so.)
        f.sync_all().with_context(|| format!("fsync {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::Evaluation;

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!(
            "rlt-evaluations-{}-{}-{}",
            std::process::id(),
            tag,
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn v(met: bool) -> Evaluation {
        Evaluation {
            met,
            value: Some(if met { 1.0 } else { 0.0 }),
            max: Some(1.0),
            target: 1.0,
            rationale: "r".into(),
            evidence: vec![],
            error: None,
            mixed: false, vacuous: false, blocked_by: None, observed: None,
        }
    }

    #[test]
    fn outcome_serializes_to_the_wire_names() {
        assert_eq!(serde_json::to_string(&Outcome::Baseline).unwrap(), "\"baseline\"");
        assert_eq!(serde_json::to_string(&Outcome::Merged).unwrap(), "\"merged\"");
        // NOT "rolledback" — a reader keys off the exact spelling.
        assert_eq!(serde_json::to_string(&Outcome::RolledBack).unwrap(), "\"rolled_back\"");
        assert_eq!(serde_json::to_string(&Outcome::NoImprovement).unwrap(), "\"no_improvement\"");
        assert_eq!(serde_json::to_string(&Outcome::NoChanges).unwrap(), "\"no_changes\"");
    }

    #[test]
    fn append_then_landed_met_roundtrips() {
        let d = tmpdir("roundtrip");
        append(&d, None, "baseline", &[("build".into(), v(true)), ("feat".into(), v(false))], Outcome::Baseline)
            .unwrap();
        let m = landed_met(&d);
        assert_eq!(m.get("build"), Some(&true));
        assert_eq!(m.get("feat"), Some(&false));
    }

    #[test]
    fn most_recent_merged_or_baseline_wins() {
        let d = tmpdir("recent");
        append(&d, None, "baseline", &[("g".into(), v(false))], Outcome::Baseline).unwrap();
        append(&d, Some(1), "worker", &[("g".into(), v(true))], Outcome::Merged).unwrap();
        assert_eq!(landed_met(&d).get("g"), Some(&true), "the newer merged row wins over baseline");
    }

    #[test]
    fn a_rolled_back_row_does_not_count_as_was_met() {
        // The poison the `outcome` field exists to prevent: a rolled-back session's not-met row
        // describes code that no longer exists. If it counted, the attempt would compare the NEXT
        // session against a phantom.
        let d = tmpdir("rolledback");
        append(&d, None, "baseline", &[("build".into(), v(true))], Outcome::Baseline).unwrap();
        append(&d, Some(1), "worker", &[("build".into(), v(false))], Outcome::RolledBack).unwrap();
        assert_eq!(
            landed_met(&d).get("build"),
            Some(&true),
            "a rolled_back row must not overwrite the baseline 'was met'"
        );
    }

    #[test]
    fn a_no_changes_row_does_not_count_as_was_met() {
        // nothing landed: base already held the last landed reading, and a no-change session must
        // not become the "was met" a later session is attempted against.
        let d = tmpdir("nochanges");
        append(&d, None, "baseline", &[("build".into(), v(true))], Outcome::Baseline).unwrap();
        append(&d, Some(1), "worker", &[("build".into(), v(false))], Outcome::NoChanges).unwrap();
        assert_eq!(landed_met(&d).get("build"), Some(&true));
        assert!(rows_for(&d, "build", true).iter().all(|r| r.outcome == Outcome::Baseline));
    }

    #[test]
    fn an_errored_landed_row_is_not_authoritative() {
        // §5.2: an evaluator that could not grade said "I don't know", not "not met". Its row is kept
        // for the audit trail but must not flip 'was met' off.
        let d = tmpdir("errored");
        append(&d, None, "baseline", &[("build".into(), v(true))], Outcome::Baseline).unwrap();
        append(&d, Some(1), "worker", &[("build".into(), Evaluation::failed("boom"))], Outcome::Merged).unwrap();
        assert_eq!(landed_met(&d).get("build"), Some(&true), "an errored merged row is ignored");
    }

    #[test]
    fn an_evaluator_with_no_landed_row_was_never_met() {
        // The freshness floor: never-met → cannot regress. No file, then only a rolled_back row.
        let d = tmpdir("never");
        assert!(!landed_met(&d).contains_key("ghost"), "no file → no history");
        append(&d, Some(1), "worker", &[("ghost".into(), v(false))], Outcome::RolledBack).unwrap();
        assert!(!landed_met(&d).contains_key("ghost"), "only a rolled_back row → still never met");
    }

    #[test]
    fn a_failed_write_is_a_hard_error_not_a_swallow() {
        // Put a FILE where `rlt/` must go so `rlt/private/` cannot be created → the open
        // fails. Unlike bus.rs, append must PROPAGATE that, not swallow it: this is attempt state.
        let d = tmpdir("hard");
        std::fs::write(d.join("rlt"), "not a dir").unwrap();
        let r = append(&d, None, "baseline", &[("g".into(), v(true))], Outcome::Baseline);
        assert!(r.is_err(), "an evaluations.jsonl write failure must be a hard error");
    }

    #[test]
    fn empty_evaluations_writes_nothing() {
        let d = tmpdir("empty");
        append(&d, None, "baseline", &[], Outcome::Baseline).unwrap();
        assert!(!crate::paths::evaluations_jsonl(&d).exists(), "no evaluations → no file created");
    }

    /// A ratchet regression is RECORDED on the row of the evaluator that regressed — evaluator, old value
    /// and new value — and on no other row; an unmarked row reads back exactly as before.
    #[test]
    fn a_ratchet_regression_is_recorded_with_its_old_and_new_value() {
        let d = tmpdir("ratchet");
        let regs = [
            RatchetRegression { evaluator: "cc".into(), from: Some(10.0), to: Some(12.5) },
            RatchetRegression { evaluator: "mut".into(), from: Some(71.0), to: None },
        ];
        let rows = [("cc".to_string(), v(true)), ("mut".to_string(), Evaluation::failed("boom")), ("ok".to_string(), v(true))];
        append_marked(&d, Some(3), "worker", &rows, Outcome::RolledBack, &regs).unwrap();
        let cc = rows_for(&d, "cc", false);
        assert_eq!(cc[0].ratchet, Some(RatchetMark { from: Some(10.0), to: Some(12.5) }));
        assert_eq!(cc[0].outcome, Outcome::RolledBack);
        assert_eq!(rows_for(&d, "mut", false)[0].ratchet, Some(RatchetMark { from: Some(71.0), to: None }));
        assert_eq!(rows_for(&d, "ok", false)[0].ratchet, None);
        let text = std::fs::read_to_string(crate::paths::evaluations_jsonl(&d)).unwrap();
        assert_eq!(text.matches("\"ratchet\"").count(), 2, "only the regressed rows carry a mark: {text}");
    }

    /// The kept evidence is stamped on the row of the evaluator it was kept for, and on no other row —
    /// a row with nothing kept carries neither key, so an old ledger reads unchanged.
    #[test]
    fn kept_evidence_is_stamped_on_its_own_row_only() {
        let d = tmpdir("evidence");
        let mut kept = HashMap::new();
        kept.insert("lint".to_string(), (vec!["rlt/private/evidence/r/2/lint/cc.sarif".to_string()], vec!["x: refused".to_string()]));
        let rows = [("lint".to_string(), v(true)), ("ok".to_string(), v(true))];
        append_full(&d, Some(2), "worker", &rows, Outcome::Merged, &[], &kept).unwrap();
        let lint = &rows_for(&d, "lint", false)[0];
        assert_eq!(lint.evidence_saved, ["rlt/private/evidence/r/2/lint/cc.sarif"]);
        assert_eq!(lint.evidence_skipped, ["x: refused"]);
        let text = std::fs::read_to_string(crate::paths::evaluations_jsonl(&d)).unwrap();
        assert_eq!(text.matches("evidence_saved").count(), 1, "only the lint row carries it: {text}");
    }

    #[test]
    fn absent_value_stays_absent_on_the_wire() {
        // A numberless evaluator ({"met":true}) must NOT invent a 0 on disk — the same faithfulness
        // model::Evaluation guarantees.
        let d = tmpdir("absent");
        let numberless = Evaluation {
            met: true,
            value: None,
            max: None,
            target: 1.0,
            rationale: String::new(),
            evidence: vec![],
            error: None,
            mixed: false, vacuous: false, blocked_by: None, observed: None,
        };
        append(&d, None, "baseline", &[("g".into(), numberless)], Outcome::Baseline).unwrap();
        let line = std::fs::read_to_string(crate::paths::evaluations_jsonl(&d)).unwrap();
        assert!(!line.contains("value"), "absent value must not serialize: {line}");
        assert!(!line.contains("max"), "absent max must not serialize: {line}");
    }
}
