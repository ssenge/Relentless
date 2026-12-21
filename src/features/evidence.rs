//! The evidence feature: after verifying, keep the files each evaluation cites, and hand what was kept to
//! the evaluation ledger and the run report (`core::evidence` does the copying).
//!
//! Called where an evaluation is PRODUCED — the baseline pass, the run-set after a session (`evaluate::run_set`), the driver's `run_evaluator` —
//! because that is the one moment the evaluator's scratch is known to be the right one: a driver may
//! attempt an evaluation sessions after it was verified, and by then the session's scratch is another one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::context::LoopState;
use crate::core::evidence::{self, Budget, Kept, Roots};
use crate::core::model::Evaluation;

/// The run's evidence state, in the run's `ext` store.
#[derive(Default)]
pub struct EvidenceState {
    /// this run's id — the directory level that keeps two runs' session numbers apart.
    run_id: Option<String>,
    /// the run-wide byte budget, built from `evaluator.evidence_max_mb` on first use.
    budget: Option<Budget>,
    /// per evaluator: the evaluation whose evidence was kept last, and what became of it. The evaluation is
    /// kept so a reader pairs the copies with THAT evaluation only — a rollback restores an older one.
    last: HashMap<String, (Evaluation, Kept)>,
}

/// Start the run's evidence directory under `run_id`. Both entry points call it once, at boot.
pub fn begin(ctx: &mut LoopState, run_id: &str) {
    ctx.ext.get::<EvidenceState>().run_id = Some(run_id.to_string());
}

/// `rlt/private/evidence/<run>/` — this run's evidence.
fn run_dir(ctx: &mut LoopState) -> PathBuf {
    let run = ctx.ext.get::<EvidenceState>().run_id.clone().unwrap_or_else(|| "run".into());
    crate::paths::evidence_dir(&ctx.dir).join(run)
}

/// Keep the evidence of every evaluation in `fresh`, verified in `session` (`None` = the baseline pass).
/// Never fails: what cannot be kept is recorded with its reason and warned about.
/// `tier` is the one the evaluators ran in — it decides where their scratch was.
pub fn keep(ctx: &mut LoopState, session: Option<u32>, fresh: &[(String, Evaluation)], tier: crate::isolation::Isolation) {
    let cap = ctx.cfg.evaluator.evidence_max_mb;
    let roots = Roots { scratch: crate::core::evaluator::scratch_path(&ctx.dir, session, tier), project: ctx.dir.clone() };
    let label = session.map_or_else(|| "baseline".to_string(), |s| s.to_string());
    let base = run_dir(ctx).join(label);
    let st = ctx.ext.get::<EvidenceState>();
    let budget = st.budget.get_or_insert_with(|| Budget::mb(cap));
    for (evaluator, v) in fresh {
        if v.evidence.is_empty() {
            st.last.remove(evaluator);
            continue;
        }
        let was_hit = budget.hit;
        let kept = evidence::persist(&v.evidence, &roots, &base.join(evidence::dir_name(evaluator)), budget);
        for why in &kept.skipped {
            eprintln!("  ⚠ evidence of `{evaluator}` not kept — {why}");
        }
        if budget.hit && !was_hit {
            eprintln!("  ⚠ evidence size cap reached ({cap} MB this run, `evaluator.evidence_max_mb`) — the run goes on");
        }
        st.last.insert(evaluator.clone(), (v.clone(), kept));
    }
}

/// The kept evidence of `v`, if `v` is the evaluation it was kept for: `(saved, skipped)`.
fn kept_for<'a>(st: &'a EvidenceState, evaluator: &str, v: &Evaluation) -> Option<&'a Kept> {
    st.last.get(evaluator).filter(|(was, _)| was == v).map(|(_, k)| k)
}

/// For the evaluation ledger: per evaluator in `fresh`, its kept copies (project-relative) and skips.
pub fn for_ledger(ctx: &mut LoopState, fresh: &[(String, Evaluation)]) -> HashMap<String, (Vec<String>, Vec<String>)> {
    let dir = ctx.dir.clone();
    let st = ctx.ext.get::<EvidenceState>();
    fresh
        .iter()
        .filter_map(|(evaluator, v)| {
            let k = kept_for(st, evaluator, v)?;
            let saved = k.saved.iter().map(|p| relative(&dir, p)).collect();
            Some((evaluator.clone(), (saved, k.skipped.clone())))
        })
        .collect()
}

/// For the report: the kept copies of `v` (as `evaluator`'s evaluation), as given — absolute when `dir` is.
pub fn saved_for(ctx: &mut LoopState, evaluator: &str, v: &Evaluation) -> Vec<PathBuf> {
    kept_for(ctx.ext.get::<EvidenceState>(), evaluator, v).map(|k| k.saved.clone()).unwrap_or_default()
}

/// Every evaluator's last kept evaluation and its copies — the report pairs each with the evaluation it shows.
pub fn all_saved(ctx: &mut LoopState) -> HashMap<String, (Evaluation, Vec<PathBuf>)> {
    let st = ctx.ext.get::<EvidenceState>();
    st.last.iter().map(|(j, (v, k))| (j.clone(), (v.clone(), k.saved.clone()))).collect()
}

/// This run's evidence directory, once anything was kept in it.
pub fn run_dir_if_used(ctx: &mut LoopState) -> Option<PathBuf> {
    Some(run_dir(ctx)).filter(|d| d.is_dir())
}

/// `p` relative to the project, for the ledger — the project may move, the layout does not.
fn relative(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir).unwrap_or(p).to_string_lossy().into_owned()
}
