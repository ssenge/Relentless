//! The numeric RATCHET and the attempt's own history — `rollbacks`, `consecutive_rollbacks`,
//! `no_improvements`, `consecutive_no_improvements`, `no_changes`, `consecutive_no_changes`,
//! `oscillating`, `ratchet_regressed`, `<evaluator>.ref`.
//!
//! # Why these are process-internal terms, not evaluators
//!
//! `stalled` is an evaluator that reads `evaluations.jsonl`, and that file sits in the worker's writable cwd
//! under `isolation: none` — a PROTOCOL boundary, not a permission one. Everything here is computed
//! from what the ATTEMPT decided, in the loop's own memory, and only PERSISTED (to `rlt/private/`) so a
//! resume can pick it up. So, like `over_iterations`, these terms are unfakeable on every tier and
//! may sit in `abort_if`.
//!
//! # The ratchet in one sentence
//!
//! A ratcheted evaluator's `value` may not get worse than it was at the last KEPT attempt, by more than its
//! tolerance. Before the first keep, the reference is the configured seed (`baseline:`) or, without
//! one, the pre-session baseline pass. A regression beyond tolerance is an attempt regression: the
//! session is rolled back under `gate_regressions: true` (the default).

use crate::core::model::Evaluation;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Which way is BETTER for a ratcheted evaluator's `value`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// higher is better (coverage, mutation score).
    Up,
    /// lower is better (complexity, duplication, latency).
    Down,
}

/// One evaluator's ratchet: `sequence.ratchet.<evaluator>` in YAML, [`crate::driver::Relentless::ratchet`] in Rust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ratchet {
    /// REQUIRED — there is no sensible default for which way is better.
    pub direction: Direction,
    /// how much worse than the reference is still accepted, in the evaluator's own units. Default 0.
    #[serde(default)]
    pub tolerance: f64,
    /// the same allowance as a percentage of the reference. With both set, the LARGER one applies.
    #[serde(default)]
    pub tolerance_pct: Option<f64>,
    /// the seeded reference for session 1. Absent ⇒ the baseline pass measures it.
    #[serde(default)]
    pub baseline: Option<f64>,
}

impl Ratchet {
    /// Higher is better, with an absolute `tolerance`.
    pub fn up(tolerance: f64) -> Ratchet {
        Ratchet { direction: Direction::Up, tolerance, tolerance_pct: None, baseline: None }
    }
    /// Lower is better, with an absolute `tolerance`.
    pub fn down(tolerance: f64) -> Ratchet {
        Ratchet { direction: Direction::Down, tolerance, tolerance_pct: None, baseline: None }
    }
    /// Add a percentage allowance (of the reference); the larger allowance wins.
    pub fn tolerance_pct(mut self, pct: f64) -> Ratchet {
        self.tolerance_pct = Some(pct);
        self
    }
    /// Seed the reference for session 1.
    pub fn baseline(mut self, v: f64) -> Ratchet {
        self.baseline = Some(v);
        self
    }

    /// Refuse a ratchet that cannot mean anything: a negative or non-finite allowance, a NaN seed.
    pub fn validate(&self, evaluator: &str) -> Result<()> {
        let bad = |what: &str, v: f64| v.is_nan() || v.is_infinite() || (what != "baseline" && v < 0.0);
        if bad("tolerance", self.tolerance) {
            bail!("ratchet `{evaluator}`: `tolerance` must be a finite number >= 0, got {}", self.tolerance);
        }
        if let Some(p) = self.tolerance_pct.filter(|p| bad("tolerance_pct", *p)) {
            bail!("ratchet `{evaluator}`: `tolerance_pct` must be a finite number >= 0, got {p}");
        }
        if let Some(b) = self.baseline.filter(|b| bad("baseline", *b)) {
            bail!("ratchet `{evaluator}`: `baseline` must be a finite number, got {b}");
        }
        Ok(())
    }

    /// The accepted worsening against `reference`: the larger of the absolute and the relative one.
    pub fn allowance(&self, reference: f64) -> f64 {
        let pct = self.tolerance_pct.map(|p| reference.abs() * p / 100.0).unwrap_or(0.0);
        self.tolerance.max(pct)
    }

    /// Did `now` move the WRONG way from `reference` by more than the allowance?
    ///
    /// The epsilon is float noise, not policy: `0.1 + 0.2` against a reference of `0.3` with zero
    /// tolerance must not read as a regression.
    pub fn regressed(&self, reference: f64, now: f64) -> bool {
        let worse = match self.direction {
            Direction::Up => reference - now,
            Direction::Down => now - reference,
        };
        worse > self.allowance(reference) + 1e-9 * reference.abs().max(1.0)
    }

    /// Did `now` move the GOOD way from `reference` by more than the allowance? The mirror of
    /// [`Self::regressed`] — what `merge_requires_improvement` counts as a ratcheted improvement, so
    /// noise inside the tolerance is no more an improvement than it is a regression.
    pub fn improved(&self, reference: f64, now: f64) -> bool {
        let better = match self.direction {
            Direction::Up => now - reference,
            Direction::Down => reference - now,
        };
        better > self.allowance(reference) + 1e-9 * reference.abs().max(1.0)
    }
}

/// `sequence.ratchet.<evaluator>` AS WRITTEN: a [`Ratchet`] whose `direction` may be left out for a
/// evaluator that states its own — a metric evaluator (its threshold: `max:` ⇒ down, `min:` ⇒ up, checked
/// against the metric's direction in the report at every run) or a score evaluator (higher is better).
/// Assembly resolves it into a [`Ratchet`]; any other evaluator without a `direction` is refused there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RatchetCfg {
    /// which way is better. Required, except for a metric or score evaluator, which states its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    /// how much worse than the reference is still accepted, in the evaluator's own units. Default 0.
    #[serde(default)]
    pub tolerance: f64,
    /// the same allowance as a percentage of the reference. With both set, the LARGER one applies.
    #[serde(default)]
    pub tolerance_pct: Option<f64>,
    /// the seeded reference for session 1. Absent ⇒ the baseline pass measures it.
    #[serde(default)]
    pub baseline: Option<f64>,
}

impl From<Ratchet> for RatchetCfg {
    fn from(r: Ratchet) -> Self {
        RatchetCfg { direction: Some(r.direction), tolerance: r.tolerance, tolerance_pct: r.tolerance_pct, baseline: r.baseline }
    }
}

impl RatchetCfg {
    /// Refuse numbers that cannot mean anything — [`Ratchet::validate`], whatever the direction.
    pub fn validate(&self, evaluator: &str) -> Result<()> {
        self.resolve(Some(Direction::Up)).expect("a direction was given").validate(evaluator)
    }

    /// The [`Ratchet`] this entry means, with `implied` standing in for a missing `direction`
    /// (`None` when the evaluator states none either — the caller refuses that).
    pub fn resolve(&self, implied: Option<Direction>) -> Option<Ratchet> {
        Some(Ratchet {
            direction: self.direction.or(implied)?,
            tolerance: self.tolerance,
            tolerance_pct: self.tolerance_pct,
            baseline: self.baseline,
        })
    }
}

/// The ratchets whose `direction` is written out — every one a driver declares (it constructs a
/// [`Ratchet`]); a YAML entry that leaves it to its evaluator is resolved by assembly instead.
pub fn resolve_explicit(cfg: &BTreeMap<String, RatchetCfg>) -> BTreeMap<String, Ratchet> {
    cfg.iter().filter_map(|(n, c)| c.resolve(None).map(|r| (n.clone(), r))).collect()
}

/// One ratchet regression, as the attempt recorded it: the evaluator, the reference it was held to, and
/// what it measured. `to: None` = the evaluator errored or emitted no number — it could not show that it
/// is no worse, and a ratchet never passes on an unmeasured value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RatchetRegression {
    pub evaluator: String,
    pub from: Option<f64>,
    pub to: Option<f64>,
}

/// What one attempt did with its span — the input to [`Attempt::record`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptDecision {
    /// the span merged onto base.
    Kept,
    /// the regression policy discarded it.
    RolledBack,
    /// `merge_requires_improvement` refused it: nothing regressed, but nothing improved either. Not
    /// a rollback — it neither counts for `rollbacks` nor extends or breaks the streak.
    NoImprovement,
    /// the span changed nothing git-visible: nothing to merge, nothing discarded. Like
    /// `NoImprovement` it neither counts for `rollbacks` nor extends or breaks either streak.
    NoChanges,
    /// nothing was decided (a veto, a conflict, no session branch).
    Nothing,
}

/// `oscillating`'s default window: how many earlier sessions a repeat may reach back to.
pub const DEFAULT_OSCILLATION_WINDOW: usize = 4;

/// How many signatures are kept. Far above any sane window; it only bounds the persisted file.
const HISTORY_CAP: usize = 64;

/// The attempt's persisted state — everything the terms read. `rlt/private/attempt.json`, and a copy on
/// every driver `Attempt` call record so a resume restores it as of the last kept attempt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AttemptState {
    /// the ratchet references: each ratcheted evaluator's value at the last kept attempt (or its seed).
    #[serde(default)]
    pub refs: BTreeMap<String, f64>,
    /// sessions the regression policy rolled back, this run.
    #[serde(default)]
    pub rollbacks: u32,
    /// rollbacks since the last kept attempt.
    #[serde(default)]
    pub consecutive_rollbacks: u32,
    /// sessions `merge_requires_improvement` refused this run — never counted as rollbacks.
    #[serde(default)]
    pub no_improvements: u32,
    /// no_improvement attempts since the last kept attempt. A rollback neither extends nor breaks it.
    #[serde(default)]
    pub consecutive_no_improvements: u32,
    /// sessions that changed nothing git-visible this run (an idle worker) — never rollbacks.
    #[serde(default)]
    pub no_changes: u32,
    /// no-change attempts since the last kept attempt. A rollback or a no_improvement neither extends nor
    /// breaks it.
    #[serde(default)]
    pub consecutive_no_changes: u32,
    /// one signature per verified attempt, oldest first: the sorted names of the evaluators that were
    /// failing (see [`signature`]).
    #[serde(default)]
    pub signatures: Vec<Vec<String>>,
    /// the ratchet regressions of the MOST RECENT verified attempt (backs `ratchet_regressed`).
    #[serde(default)]
    pub last_ratchet: Vec<RatchetRegression>,
    /// per ratcheted evaluator with a BASIS (a score evaluator's `definition@version`), the basis its
    /// reference was taken under. Two scoring definitions' numbers are not comparable, so a
    /// reference whose basis is not the configured one is reset ([`Attempt::restore`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bases: BTreeMap<String, String>,
}

impl AttemptState {
    /// The reference a ratcheted evaluator is currently held to.
    pub fn reference(&self, evaluator: &str) -> Option<f64> {
        self.refs.get(evaluator).copied()
    }

    /// Did the most recent verified attempt record a ratchet regression?
    pub fn ratchet_regressed(&self) -> bool {
        !self.last_ratchet.is_empty()
    }

    /// A→B→A: the latest signature is non-empty and equals one of the `window` signatures before it,
    /// with at least one DIFFERENT signature in between. An all-green signature never counts —
    /// returning to a good state is not oscillation — and fewer than three verified attempts never do.
    pub fn oscillating(&self, window: usize) -> bool {
        let Some((cur, earlier)) = self.signatures.split_last() else { return false };
        if cur.is_empty() {
            return false;
        }
        let recent = &earlier[earlier.len().saturating_sub(window)..];
        recent
            .iter()
            .enumerate()
            .any(|(i, s)| s == cur && recent[i + 1..].iter().any(|t| t != cur))
    }
}

/// The ratchet configuration plus the state it drives — owned by the engine, so the terms read the
/// loop's own memory.
#[derive(Debug, Clone)]
pub struct Attempt {
    pub specs: BTreeMap<String, Ratchet>,
    pub window: usize,
    pub state: AttemptState,
    /// the configured basis of each ratcheted evaluator that has one (see [`AttemptState::bases`]).
    pub bases: BTreeMap<String, String>,
}

impl Default for Attempt {
    fn default() -> Self {
        Attempt::new(BTreeMap::new(), DEFAULT_OSCILLATION_WINDOW)
    }
}

impl Attempt {
    /// A fresh attempt; every seeded `baseline:` is the reference from the start.
    pub fn new(specs: BTreeMap<String, Ratchet>, window: usize) -> Attempt {
        let refs = specs.iter().filter_map(|(n, s)| s.baseline.map(|b| (n.clone(), b))).collect();
        Attempt { specs, window, state: AttemptState { refs, ..AttemptState::default() }, bases: BTreeMap::new() }
    }

    /// Give evaluators a BASIS — what their values are comparable under (a score evaluator's
    /// `definition@version`). Every reference taken from now on is stamped with it.
    pub fn with_bases(mut self, bases: BTreeMap<String, String>) -> Attempt {
        self.bases = bases;
        self.stamp_all();
        self
    }

    /// Stamp the basis of every reference the attempt holds.
    fn stamp_all(&mut self) {
        let names: Vec<String> = self.state.refs.keys().cloned().collect();
        for n in names {
            self.stamp(&n);
        }
    }

    fn stamp(&mut self, evaluator: &str) {
        if let Some(b) = self.bases.get(evaluator) {
            self.state.bases.insert(evaluator.to_string(), b.clone());
        }
    }

    /// Adopt a persisted state (a resume). A reference taken under ANOTHER basis than the configured
    /// one — the scoring definition changed between the runs — is not comparable, so it is RESET:
    /// to the reference this attempt already holds (the baseline pass just measured it under the new
    /// basis), else to none (the next kept attempt sets it). Returns one warning per reset.
    pub fn restore(&mut self, persisted: AttemptState) -> Vec<String> {
        let current = std::mem::replace(&mut self.state, persisted);
        let mut warnings = Vec::new();
        for (evaluator, basis) in &self.bases {
            let was = self.state.bases.get(evaluator);
            if !self.state.refs.contains_key(evaluator) || was == Some(basis) {
                continue;
            }
            match current.refs.get(evaluator) {
                Some(r) => self.state.refs.insert(evaluator.clone(), *r),
                None => self.state.refs.remove(evaluator),
            };
            warnings.push(format!(
                "ratchet `{evaluator}`: its reference was taken under {}, not {basis} — scores of two definitions are not comparable, so the reference is reset",
                was.map(String::as_str).unwrap_or("an unrecorded definition")
            ));
        }
        self.stamp_all();
        warnings
    }

    pub fn is_ratcheted(&self, evaluator: &str) -> bool {
        self.specs.contains_key(evaluator)
    }

    /// `oscillating` at the configured window.
    pub fn oscillating(&self) -> bool {
        self.state.oscillating(self.window)
    }

    /// Take the references from the pre-session baseline pass. Returns the warnings to print.
    ///
    /// A seed wins over the measurement; a gap between them beyond tolerance is reported as drift.
    /// Refused: a ratcheted evaluator that emits no number (no ratchet can hold it), and one that
    /// errors with no seed to fall back on (there would be nothing to compare session 1 against).
    /// An evaluator missing from `baseline` is skipped — a program's run has no baseline pass.
    pub fn seed(&mut self, baseline: &[(String, Evaluation)]) -> Result<Vec<String>> {
        let mut warnings = Vec::new();
        for (name, spec) in &self.specs {
            let Some((_, v)) = baseline.iter().find(|(n, _)| n == name) else { continue };
            if let Some(w) = Self::seed_one(&mut self.state.refs, name, spec, v)? {
                warnings.push(w);
            }
        }
        self.stamp_all();
        Ok(warnings)
    }

    fn seed_one(refs: &mut BTreeMap<String, f64>, name: &str, spec: &Ratchet, v: &Evaluation) -> Result<Option<String>> {
        if v.error.is_none() && finite(v).is_none() {
            bail!("ratcheted evaluator `{name}` emitted no `value` — a ratchet compares numbers, so this evaluator cannot be ratcheted");
        }
        match (spec.baseline, finite(v), &v.error) {
            (Some(seed), Some(now), _) if (now - seed).abs() > spec.allowance(seed) => Ok(Some(format!(
                "ratchet `{name}`: the seeded baseline {seed} and the measured {now} differ by more than the tolerance — using the seed (measurement drift?)"
            ))),
            (Some(_), _, Some(e)) => Ok(Some(format!("ratchet `{name}`: the baseline pass errored ({e}) — using the seed"))),
            (Some(_), _, _) => Ok(None),
            (None, _, Some(e)) => {
                bail!("ratcheted evaluator `{name}` errored on the baseline pass and has no `baseline:` seed to fall back on: {e}")
            }
            (None, now, None) => {
                refs.insert(name.to_string(), now.expect("checked above"));
                Ok(None)
            }
        }
    }

    /// The driver's baseline: a ratcheted evaluator asked BEFORE the first atom sets the reference
    /// (unless a seed already did). Returns a warning to print, if any.
    pub fn observe_pre_atom(&mut self, name: &str, v: &Evaluation) -> Option<String> {
        let spec = self.specs.get(name)?;
        if spec.baseline.is_none() && self.state.refs.contains_key(name) {
            return None;
        }
        let out = match Self::seed_one(&mut self.state.refs, name, spec, v) {
            Ok(w) => w,
            Err(e) => Some(format!("{e:#} — every attempt will treat it as a ratchet regression")),
        };
        self.stamp(name);
        out
    }

    /// The ratchet regressions among `fresh`. A ratcheted evaluator that errored or has no number is a
    /// regression whatever its reference; one with no reference yet cannot regress.
    pub fn check(&self, fresh: &[(String, Evaluation)]) -> Vec<RatchetRegression> {
        fresh
            .iter()
            .filter_map(|(name, v)| {
                let spec = self.specs.get(name)?;
                let from = self.state.reference(name);
                let reg = |to| Some(RatchetRegression { evaluator: name.clone(), from, to });
                match (finite(v).filter(|_| v.error.is_none()), from) {
                    (None, _) => reg(None),
                    (Some(now), Some(r)) if spec.regressed(r, now) => reg(Some(now)),
                    _ => None,
                }
            })
            .collect()
    }

    /// The ratcheted evaluators among `fresh` that IMPROVED on their reference beyond tolerance. One with
    /// no reference yet, an error or no number cannot show an improvement — and neither can a
    /// `mixed` evaluation, whose own measurements moved in different directions (a metric evaluator with
    /// `combine: all` whose tools disagree): the number moved, but it is not agreed to be better.
    pub fn improved(&self, fresh: &[(String, Evaluation)]) -> Vec<String> {
        fresh
            .iter()
            .filter(|(_, v)| !v.mixed)
            .filter(|(name, v)| {
                let (Some(spec), Some(r)) = (self.specs.get(name), self.state.reference(name)) else { return false };
                finite(v).filter(|_| v.error.is_none()).is_some_and(|now| spec.improved(r, now))
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Fold one attempt into the state: counters, the signature history, and — on a KEEP — the new
    /// references. `fresh` empty = no evaluator ran, so there is no signature to record.
    pub fn record(
        &mut self,
        decision: AttemptDecision,
        fresh: &[(String, Evaluation)],
        ratchet: &[RatchetRegression],
        signature: Vec<String>,
    ) {
        let st = &mut self.state;
        match decision {
            AttemptDecision::Kept => {
                st.consecutive_rollbacks = 0;
                st.consecutive_no_improvements = 0;
                st.consecutive_no_changes = 0;
                for (name, v) in fresh.iter().filter(|(n, _)| self.specs.contains_key(n)) {
                    if let Some(now) = finite(v).filter(|_| v.error.is_none()) {
                        st.refs.insert(name.clone(), now);
                        if let Some(b) = self.bases.get(name) {
                            st.bases.insert(name.clone(), b.clone());
                        }
                    }
                }
            }
            AttemptDecision::RolledBack => {
                st.rollbacks += 1;
                st.consecutive_rollbacks += 1;
            }
            AttemptDecision::NoImprovement => {
                st.no_improvements += 1;
                st.consecutive_no_improvements += 1;
            }
            AttemptDecision::NoChanges => {
                st.no_changes += 1;
                st.consecutive_no_changes += 1;
            }
            AttemptDecision::Nothing => {}
        }
        if !fresh.is_empty() {
            st.last_ratchet = ratchet.to_vec();
            st.signatures.push(signature);
            let excess = st.signatures.len().saturating_sub(HISTORY_CAP);
            st.signatures.drain(..excess);
        }
    }
}

/// A finite `value`, or `None` — NaN and infinities are not measurements.
fn finite(v: &Evaluation) -> Option<f64> {
    v.value.filter(|n| n.is_finite())
}

/// An attempt's evaluator-state signature: the sorted names of the in-scope evaluators that are failing (not
/// met, or errored) plus every evaluator that regressed its ratchet.
pub fn signature(
    fresh: &[(String, Evaluation)],
    in_scope: impl Fn(&str) -> bool,
    ratchet: &[RatchetRegression],
) -> Vec<String> {
    let mut out: Vec<String> = fresh
        .iter()
        .filter(|(n, v)| in_scope(n) && (!v.met || v.error.is_some()))
        .map(|(n, _)| n.clone())
        .chain(ratchet.iter().map(|r| r.evaluator.clone()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// One line per regression, for the operator's terminal.
pub fn describe(regs: &[RatchetRegression]) -> Vec<String> {
    let num = |n: Option<f64>| n.map(|v| v.to_string()).unwrap_or_else(|| "no value".into());
    regs.iter().map(|r| format!("ratchet `{}`: {} → {}", r.evaluator, num(r.from), num(r.to))).collect()
}

/// Persist the state to `rlt/private/attempt.json`. A hard error, like `evaluations::append`: a resume
/// reads it back, and a silently stale file would hand the run a clean rollback count.
pub fn save(dir: &Path, state: &AttemptState) -> Result<()> {
    let path = crate::paths::attempt_json(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(state).context("serializing the attempt state")?;
    crate::util::write_atomic(&path, &text).with_context(|| format!("writing {}", path.display()))
}

/// The persisted state, if there is a readable one.
pub fn load(dir: &Path) -> Option<AttemptState> {
    let text = std::fs::read_to_string(crate::paths::attempt_json(dir)).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests;
