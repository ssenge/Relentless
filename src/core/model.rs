//! Core data model: evaluators, evaluations, lifecycle states.
//!
//! A [`Evaluator`] is a goal made executable (§7.1 — "an evaluator IS a goal"): resolved by NAME from disk
//! (§5.1), it carries its run-set membership and the [`Lifecycle`] derived from its evaluation
//! history, so we can detect `Regressed` — an evaluator that was met and is now unmet. A [`Evaluation`] is
//! what an evaluator returns each atom.

use serde::{Deserialize, Serialize};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Derived lifecycle state of an evaluator across atoms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    /// never evaluated, or evaluated with zero progress
    Pending,
    /// evaluated, partial progress, not met
    InProgress,
    /// currently meets target
    Met,
    /// was Met in a prior atom, now unmet — first-class signal
    Regressed,
}

impl Lifecycle {
    /// A short glyph for the scoreboard.
    pub fn glyph(self) -> &'static str {
        match self {
            Lifecycle::Pending => "·",
            Lifecycle::InProgress => "◑",
            Lifecycle::Met => "✔",
            Lifecycle::Regressed => "⚠",
        }
    }
}

/// Uniform evaluator output — the evaluator contract. Every evaluator (script or LLM) prints
/// exactly this JSON to stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    pub met: bool,
    /// numeric measure the evaluator emitted: a count, a percent, or 0/1. `None` = the evaluator emitted NO
    /// number (a binary goal says only `met`; a broken evaluator emits nothing usable). `Some(0.0)` is a
    /// REAL, measured zero and is DISTINCT from absent — `coverage == 0` must tell the two
    /// apart (`core::stop`), and `evaluations.jsonl` records the difference faithfully.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// denominator for cardinal/percentage goals. Absent (`None`) for the same reasons as `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// presentational only (draws the progress bar) — deliberately NOT readable in a condition.
    #[serde(default = "one")]
    pub target: f64,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    /// set when the evaluator itself failed to run (vs. a clean "not met")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// the evaluator's own measurements moved in DIFFERENT directions (several tools, one says better,
    /// one says worse), so a ratchet must not count this evaluation as an improvement. Optional in the
    /// contract; absent = false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mixed: bool,
    /// met VACUOUSLY: there was nothing to measure (a `scope: changed` metric evaluator whose session
    /// changed no file its analyzer applies to). It moves nothing at the attempt — no improvement, no
    /// regression, and it does not replace the evaluator's last landed reading. Absent = false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vacuous: bool,
    /// what the goal waits on lies in another atom's result (a path or an atom's name), so no repair of the
    /// verified work can meet it. Optional in the contract; absent = nothing blocks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<String>,
    /// set on the evaluation of an OBSERVE-ONLY evaluator ([`Evaluator::observe`]): what it really said (`Some(true)` met,
    /// `Some(false)` not met). The evaluation itself then reads met and vacuous, so no attempt, condition or ratchet waits on
    /// it. Absent on every other evaluation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<bool>,
}

fn one() -> f64 {
    1.0
}

impl Evaluation {
    /// Construct the evaluation for an evaluator that failed to execute.
    pub fn failed(error: impl Into<String>) -> Self {
        let error = error.into();
        Evaluation {
            met: false,
            // a broken evaluator emitted no number — not a measured 0.
            value: None,
            max: None,
            target: 1.0,
            rationale: format!("evaluator failed: {error}"),
            evidence: vec![],
            error: Some(error),
            mixed: false,
            vacuous: false,
            blocked_by: None,
            observed: None,
        }
    }

    /// A BINARY evaluation: `met` and nothing else. `value` stays `None` — a binary evaluator emits no
    /// number, and flattening that to `0` is a bug rlt has already shipped once (`evaluations.rs` is
    /// deliberately careful to keep absent absent).
    pub fn binary(met: bool) -> Self {
        Evaluation {
            met,
            value: None,
            max: None,
            target: 1.0,
            rationale: String::new(),
            evidence: vec![],
            error: None,
            mixed: false,
            vacuous: false,
            blocked_by: None,
            observed: None,
        }
    }

    /// A MEASURED evaluation: `value` out of `max`.
    ///
    /// `met` is `value >= max` — a cardinal goal is met when the count reaches its denominator.
    /// (BUILD.md §0.1 gives the signature and not the rule; this is the reading that makes
    /// `scored(7.0, 10.0)` and `scored(10.0, 10.0)` mean the obvious things.) An evaluator whose
    /// threshold is NOT its denominator says so explicitly and keeps the number:
    /// `Evaluation::binary(pct >= 85.0).with_value(pct).with_max(100.0)`.
    pub fn scored(value: f64, max: f64) -> Self {
        Evaluation { met: value >= max, value: Some(value), max: Some(max), ..Evaluation::binary(false) }
    }

    // ---- CONSUMING setters, `with_`-prefixed ----
    //
    // ⛔ The prefix is not style. A reader `value(&self)` and a setter `value(self, f64)` are two
    // inherent methods with one name — E0592, Rust has no method overloading — so the pair does not
    // compile whatever their arities or receivers. The readers keep the short names because they are
    // the ones on every driver line.

    pub fn with_value(mut self, v: f64) -> Self {
        self.value = Some(v);
        self
    }
    pub fn with_max(mut self, m: f64) -> Self {
        self.max = Some(m);
        self
    }
    pub fn with_rationale(mut self, s: impl Into<String>) -> Self {
        self.rationale = s.into();
        self
    }
    pub fn with_evidence(mut self, e: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.evidence = e.into_iter().map(Into::into).collect();
        self
    }

    /// This evaluation as an OBSERVE-ONLY evaluator reports it: recorded with what it really said, but met and vacuous, so
    /// nothing waits on it and it moves nothing at the attempt (no improvement, no regression). An evaluator that failed to
    /// run is observed too: it is a broken evaluator to look at, never a halt.
    pub fn observed(self) -> Evaluation {
        let said = if self.error.is_some() { "could not run" } else if self.met { "met" } else { "NOT met" };
        Evaluation {
            met: true,
            error: None,
            vacuous: true,
            blocked_by: None,
            observed: Some(self.met && self.error.is_none()),
            rationale: format!("observed only, {said}: {}", self.rationale),
            ..self
        }
    }

    // ---- readers ----
    //
    // The fields are `pub` and stay `pub` (this crate has no facade); these exist because a driver
    // reads an evaluation inline — `if rlt.evaluate(&x).met()` — where a field access on a temporary reads
    // worse, and because `value_or` has no field twin.

    /// Did the evaluator say GOOD? On the driver path `met` ALWAYS means good — `attempt()`'s regression
    /// rule is "was met, now unmet", which only means "worse" under that convention. An inverted
    /// detector (the shipped `stalled`, met-when-bad) must be inverted before it is used here.
    pub fn met(&self) -> bool {
        self.met
    }

    /// The measured number, or `None` for a binary evaluator. ⛔ NEVER a fabricated `0` — `Some(0.0)` is
    /// a real, measured zero and the two must stay distinguishable. Compare through [`Self::value_or`].
    pub fn value(&self) -> Option<f64> {
        self.value
    }

    /// The ONE flattening helper. `d` is the DRIVER's stated fallback, at the call site, instead of
    /// a fabrication buried in the library: `if rlt.evaluate(&survey).value_or(0.0) >= 85.0 { … }`.
    pub fn value_or(&self, d: f64) -> f64 {
        self.value.unwrap_or(d)
    }

    pub fn max(&self) -> Option<f64> {
        self.max
    }
    pub fn rationale(&self) -> &str {
        &self.rationale
    }
    pub fn evidence(&self) -> &[String] {
        &self.evidence
    }

    /// Set when the evaluator failed to RUN. An evaluator with an `error` has not said "not met" — it has
    /// said "I could not grade this", which is why `attempt()` excludes it from the regression set and
    /// [`Evaluator::apply`] leaves the lifecycle untouched.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// What a [`Evaluator::native`] closure is handed.
///
/// ⛔ **The clock, randomness, the network and the environment are DELIBERATELY EXCLUDED, and this
/// type definition is where that decision lives.** A native evaluator that reads the wall clock returns
/// a different evaluation on replay, and Phase 1's fast-forward would then silently diverge from the
/// run it claims to reproduce. `EvaluatorCtx` is a pure function of committed repo state plus rlt's own
/// ledger. An evaluator that genuinely needs the clock is a [`Evaluator::script`], where the impurity lives
/// in a separate file a reviewer can see.
///
/// # What it can reach
///
/// Committed repo state (`dir`, `read`, `diff`) and rlt's own ledger (`previous`, `history`), plus
/// the other evaluators — through the SAME lazy per-atom cache `rlt.evaluate()` uses, so asking for an
/// unconsulted evaluator RUNS it, memoized, with its spend charged exactly as a direct ask would be.
/// That is the price of `met`/`evaluation` returning non-`Option` values, and it is the right price:
/// the alternative is fabricating an evaluation. Recursion (an evaluator asking for itself, directly or
/// through a cycle) is REFUSED with a [`Evaluation::failed`] naming the cycle.
pub struct EvaluatorCtx<'a> {
    source: &'a dyn EvaluatorSource,
    session: u32,
    step: &'a str,
    dir: &'a Path,
    /// captured EAGERLY at construction — see [`EvaluatorCtx::diff`].
    diff: String,
    /// the shared per-session evaluator scratch — see [`EvaluatorCtx::scratch`].
    scratch: std::path::PathBuf,
    _borrow: PhantomData<&'a ()>,
}

/// "Give me the evaluation for this evaluator, running it if needed."
///
/// The ONE seam both [`EvaluatorCtx`] construction sites go through, so they build the ctx identically
/// while seeing different evaluation stores: the facade's per-atom `RefCell` cache on the Rust path,
/// and `Engine` state on the YAML path.
pub trait EvaluatorSource {
    fn evaluation_for(&self, j: &Evaluator) -> Evaluation;
}

impl<'a> EvaluatorCtx<'a> {
    /// `diff` is the session's diff against the isolation base, captured by the CALLER before any
    /// evaluator runs — see [`EvaluatorCtx::diff`] for why it cannot be lazy.
    pub fn new(
        source: &'a dyn EvaluatorSource,
        session: u32,
        step: &'a str,
        dir: &'a Path,
        diff: String,
        scratch: std::path::PathBuf,
    ) -> EvaluatorCtx<'a> {
        EvaluatorCtx { source, session, step, dir, diff, scratch, _borrow: PhantomData }
    }

    /// The directory evaluators may WRITE this session — the same `$RLT_EVALUATOR_SCRATCH` a script evaluator
    /// gets, so a native closure and a script can hand a measurement to each other.
    ///
    /// A native evaluator is a Rust closure running IN-PROCESS, so nothing stops it writing wherever it
    /// likes; this exists so it does not have to want to. The project tree is read-only to every
    /// SCRIPT evaluator (§2.5), and a native evaluator that writes there anyway breaks the same guarantee
    /// silently instead of loudly — it is a bug either way, so point it here.
    ///
    /// Shared per session, not per evaluator: `load_ok` writes `bench.json` here, `p99_ok` reads it.
    pub fn scratch(&self) -> &Path {
        &self.scratch
    }

    /// Did `j` say GOOD? Runs `j` if this atom has not asked for it yet.
    pub fn met(&self, j: &Evaluator) -> bool {
        self.evaluation(j).met
    }

    /// `j`'s measured number, or `None` for a binary evaluator. ⛔ NEVER a fabricated `0`.
    pub fn value(&self, j: &Evaluator) -> Option<f64> {
        self.evaluation(j).value
    }

    /// `j`'s whole evaluation this atom, from the shared lazy cache (running it on a miss).
    pub fn evaluation(&self, j: &Evaluator) -> Evaluation {
        self.source.evaluation_for(j)
    }

    /// `j`'s last MERGED evaluation — `evaluations.jsonl`'s `merged`/`baseline` rows, i.e. the very
    /// baseline the regression attempt measures against, so a native evaluator and the attempt cannot
    /// disagree about what "before" means. `None` = `j` has no landed row yet.
    pub fn previous(&self, j: &Evaluator) -> Option<Evaluation> {
        crate::core::evaluations::rows_for(self.dir, &j.name, true).last().map(|r| r.evaluation())
    }

    /// `j`'s last `n` recorded evaluations, OLDEST FIRST — every outcome, not just the landed ones,
    /// because "the test count must never shrink" is a statement about the series rlt observed.
    pub fn history(&self, j: &Evaluator, n: usize) -> Vec<Evaluation> {
        let rows = crate::core::evaluations::rows_for(self.dir, &j.name, false);
        rows[rows.len().saturating_sub(n)..].iter().map(|r| r.evaluation()).collect()
    }

    pub fn session(&self) -> u32 {
        self.session
    }

    /// The atom whose session is being graded.
    pub fn atom(&self) -> &str {
        self.step
    }

    pub fn dir(&self) -> &Path {
        self.dir
    }

    /// Read a project file, RELATIVE to the project dir — which is the whole reason this exists
    /// beside [`Self::dir`]: it is the one place that rule is enforced, and it is what makes a
    /// evaluator relocatable.
    ///
    /// ponytail: no path-traversal check. CEILING: `read("../../etc/passwd")` resolves. Harmless
    /// today (the path is a literal in the driver's own compiled source, not worker-authored).
    /// UPGRADE PATH: reject `..` the first time an evaluator reads a path the worker can influence.
    pub fn read(&self, rel: &str) -> anyhow::Result<String> {
        let p = self.dir.join(rel);
        std::fs::read_to_string(&p).map_err(|e| anyhow::anyhow!("reading {}: {e}", p.display()))
    }

    /// This session's diff against the isolation base, captured EAGERLY when the ctx was built.
    ///
    /// The `&str` return says so. It is not lazy on purpose: a lazy read would see the tree AFTER
    /// some other evaluator's script had perturbed it, and determinism is this type's whole reason for
    /// its shape.
    pub fn diff(&self) -> &str {
        &self.diff
    }
}

/// A [`EvaluatorKind::Native`] body.
///
/// `Arc` rather than `Box` because [`Evaluator`] derives `Clone`, and that derive is load-bearing —
/// `snapshot_goal_state`/`restore_goal_state` clone the whole evaluator set every attempt. `Send + Sync`
/// pre-pays parallel evaluator evaluation; it costs a closure author nothing today.
pub type NativeFn = Arc<dyn Fn(&EvaluatorCtx<'_>) -> Evaluation + Send + Sync>;

/// How a resolved evaluator runs. On the YAML path the kind is decided by the FILE EXTENSION at
/// resolution time (§5.1): `.sh` ⇒ Script, `.md` ⇒ Llm. There is no `kind:` key and no registry —
/// the old serde-tagged `EvaluatorSpec` enum is gone. A Rust driver names the kind directly with
/// [`Evaluator::script`] / [`Evaluator::rubric`] / [`Evaluator::native`].
///
/// ⚠ `Debug` is HAND-WRITTEN because [`EvaluatorKind::Native`] holds an `Arc<dyn Fn>`, which is not
/// `Debug` — and requiring it would be a tax on every closure a driver writes. [`Evaluator`]'s own
/// derives then still compile.
#[derive(Clone)]
pub enum EvaluatorKind {
    /// a script whose stdout is the evaluation JSON. `path` is the resolved file.
    Script { path: PathBuf },
    /// an LLM rubric ⇒ a tools-off call on the RULER. `path` is the resolved rubric file; `inputs`
    /// come from ITS OWN yaml frontmatter (§5.1), read at resolution time — no registry.
    Llm { path: PathBuf, inputs: Vec<String> },
    /// a Rust closure over a [`EvaluatorCtx`] — DRIVER-ONLY, `evaluators::resolve` never produces one.
    ///
    /// Justified on speed (no subprocess, no fork per evaluator) and on being compiler-checked.
    /// ⛔ NEVER on security: the isolation carve-out already protects script evaluators, and a script
    /// evaluator can be given context via env, so "compiled in, therefore unrewritable" is not a
    /// property `native` uniquely buys at the level that matters.
    Native { f: NativeFn },
    /// one number read from the session's shared `swe-metrics measure` report, held to a threshold
    /// ([`crate::metrics`]). YAML: an `evaluators.<name>.metric:` block, not a file.
    Metric(Box<crate::metrics::MetricEvaluator>),
    /// swe-metrics' quality score of the session's shared report, scored against the incumbent's
    /// report ([`crate::metrics`]). YAML: an `evaluators.<name>.score:` block, not a file.
    Score(Box<crate::metrics::ScoreEvaluator>),
    /// a command held to its exit code: met when it exits 0 ([`CommandEvaluator`]). YAML: a
    /// `evaluators.<name>.command:` entry, not a file.
    Command(Box<CommandEvaluator>),
}

/// A COMMAND evaluator: a shell command run in the project (the evaluator's working directory), met when it exits 0. The
/// last lines of its output are the rationale; `path` entries (relative to the project) go in front of `PATH`.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandEvaluator {
    pub command: String,
    pub path: Vec<String>,
}

impl CommandEvaluator {
    pub fn new(command: impl Into<String>) -> CommandEvaluator {
        CommandEvaluator { command: command.into(), path: vec![] }
    }

    /// Directories (relative to the project) put in front of `PATH` for the command.
    pub fn path(mut self, dirs: impl IntoIterator<Item = impl Into<String>>) -> CommandEvaluator {
        self.path = dirs.into_iter().map(Into::into).collect();
        self
    }
}

impl std::fmt::Debug for EvaluatorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EvaluatorKind::Script { path } => f.debug_struct("Script").field("path", path).finish(),
            EvaluatorKind::Llm { path, inputs } => {
                f.debug_struct("Llm").field("path", path).field("inputs", inputs).finish()
            }
            EvaluatorKind::Native { .. } => f.debug_struct("Native").finish_non_exhaustive(),
            EvaluatorKind::Metric(m) => f.debug_tuple("Metric").field(m).finish(),
            EvaluatorKind::Score(s) => f.debug_tuple("Score").field(s).finish(),
            EvaluatorKind::Command(c) => f.debug_tuple("Command").field(c).finish(),
        }
    }
}

impl EvaluatorKind {
    /// A short display tag for the scoreboard/dashboard.
    pub fn tag(&self) -> &'static str {
        match self {
            EvaluatorKind::Script { .. } => "script",
            EvaluatorKind::Llm { .. } => "llm",
            EvaluatorKind::Native { .. } => "native",
            EvaluatorKind::Metric(_) => "metric",
            EvaluatorKind::Score(_) => "score",
            EvaluatorKind::Command(_) => "command",
        }
    }
}

/// An evaluator's yield: how many unmet evaluations it decides its atom with before it gives way, and it gives way at once when
/// an unmet evaluation repeats the one before (a repair changed nothing: the atom would only be stopped there). The count is
/// shared by every clone of the evaluator (an atom's repair rounds and tiers), so it is one count per atom run; a met evaluation
/// clears the shortfall it left. [`YieldAfter::pending`] is that shortfall, for the one who hands it to the humans.
#[derive(Debug, Clone)]
pub struct YieldAfter {
    pub limit: u32,
    state: Arc<YieldState>,
}

#[derive(Debug, Default)]
struct YieldState {
    unmet: std::sync::atomic::AtomicU32,
    /// the rationale of the last unmet evaluation that decided
    last: std::sync::Mutex<Option<String>>,
    /// it has yielded: it stays out of the way for the rest of the atom run
    yielded: std::sync::atomic::AtomicBool,
    shortfall: std::sync::Mutex<Option<String>>,
}

impl YieldAfter {
    /// A yield after `limit` unmet evaluations.
    pub fn new(limit: u32) -> YieldAfter {
        YieldAfter { limit, state: Arc::default() }
    }

    /// The evaluation this evaluator's atom counts: `evaluation` while it is met or within the limit, else the observed-only reading
    /// of it, marked as a yield (and kept as the shortfall until an evaluation is met). An evaluator that could not run counts as unmet.
    pub fn count(&self, name: &str, evaluation: Evaluation) -> Evaluation {
        use std::sync::atomic::Ordering;
        if evaluation.met && evaluation.error.is_none() {
            *self.shortfall() = None;
            return evaluation;
        }
        let unmet = self.state.unmet.fetch_add(1, Ordering::SeqCst) + 1;
        let repeated = self.last().as_deref() == Some(evaluation.rationale.as_str());
        if unmet <= self.limit && !repeated && !self.state.yielded.load(Ordering::SeqCst) {
            *self.last() = Some(evaluation.rationale.clone());
            return evaluation;
        }
        self.state.yielded.store(true, Ordering::SeqCst);
        let why = if repeated { "at the same failure".to_string() } else { format!("after {}", self.limit) };
        let mut seen = evaluation.observed();
        seen.rationale = seen.rationale.replacen("observed only", &format!("yielded {why}"), 1);
        eprintln!("  yielded: `{name}` no longer decides ({why}). {}", seen.rationale);
        *self.shortfall() = Some(seen.rationale.clone());
        seen
    }

    /// The reason of the latest yield, until a later evaluation is met.
    pub fn pending(&self) -> Option<String> {
        self.shortfall().clone()
    }

    fn last(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.state.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn shortfall(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.state.shortfall.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// An inline evaluator's limit: how often it may send one session back to work. An evaluator that is still not met after that
/// lets the agent stop, and the attempt decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inline {
    pub max_blocks: u32,
}

impl Inline {
    /// The blocks an inline evaluator gets in one session unless it says otherwise.
    pub const DEFAULT_BLOCKS: u32 = 3;
}

impl Default for Inline {
    fn default() -> Inline {
        Inline { max_blocks: Inline::DEFAULT_BLOCKS }
    }
}

/// An rubric evaluator's own ruler ([`Evaluator::agent`], [`Evaluator::model`], [`Evaluator::effort`]); each `None` falls
/// back to the run's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EvaluatorRuler {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// An evaluator — a goal, made executable. Resolved by NAME from disk (§5.1); it carries its DoD-set
/// membership and its runtime lifecycle.
#[derive(Debug, Clone)]
pub struct Evaluator {
    /// the evaluator's NAME — the filename stem it was resolved from, and the id conditions reference.
    pub name: String,
    /// how it runs — decided by the resolved file's extension (§5.1).
    pub kind: EvaluatorKind,
    /// named in `sequence.invariants` — must STAY met.
    pub invariant: bool,
    /// in the DoD-set (`until` ∪ `invariants`) — the set the AGGREGATES range over (§5.3). A
    /// evaluator named ONLY in an `if` condition (e.g. `stalled`) is in the run-set but NOT the DoD-set,
    /// so `all_goals` can't be blocked on "we got stuck".
    pub in_dod: bool,
    /// PER-EVALUATOR timeout override, in seconds. `None` = the run-level `evaluator.timeout` (300s), which
    /// is what every YAML-resolved evaluator uses — there is no per-evaluator `timeout:` key. It exists for
    /// the driver path, where a 40-minute load test and a 2-second build check are both ordinary and
    /// one run-level number cannot serve both. Meaningless for [`EvaluatorKind::Native`] (no subprocess
    /// to kill).
    pub timeout: Option<u64>,
    /// OBSERVE-ONLY: the evaluator runs and its evaluation is recorded and reported, but it never decides. Its evaluation reads
    /// met (see [`Evaluation::observed`]), so a new evaluator can be calibrated against real work (how often it would have
    /// blocked, and whether it was right) before it is enforced. Set with [`Evaluator::observe`].
    pub observe: bool,
    /// YIELD: the evaluator decides its atom for its first `limit` unmet evaluations; after that an unmet evaluation reads like an
    /// observe-only one (met, with what it really said), so an attempt that cannot be reached never blocks a run for ever.
    /// See [`YieldAfter`]. Set with [`Evaluator::yield_after`].
    pub yield_after: Option<YieldAfter>,
    /// INLINE EVALUATOR: the evaluator also runs inside the worker's own session, when the agent tries to stop (Claude Code's
    /// Stop hook): an evaluator that is not met blocks the stop once and says why, and the agent goes on in the same session.
    /// It is a nudge, not the contract: the same evaluator still runs at the attempt. Set with [`Evaluator::inline`].
    pub inline: Option<Inline>,
    /// PER-EVALUATOR ruler for an rubric evaluator: its own agent, model and effort. `None` = the run's ruler,
    /// which is what every YAML-resolved evaluator uses. Set with [`Evaluator::agent`] / [`Evaluator::model`] /
    /// [`Evaluator::effort`]; meaningless for every other kind.
    pub ruler: Option<EvaluatorRuler>,

    // ---- runtime state ----
    pub state: Lifecycle,
    pub last_evaluation: Option<Evaluation>,
    /// has this evaluator EVER been met during this run? (drives regression detection)
    pub ever_met: bool,
}

impl Evaluator {
    /// An LLM RUBRIC evaluator: the `.md` file IS the prompt, graded by the RULER. Costs a model call.
    ///
    /// `path_md` is taken verbatim and resolved against the project dir when the evaluator RUNS, not
    /// here — a driver constructs its evaluators above `Relentless::open(dir)` (the builder chain is
    /// self-consuming, so it must), and a constructor therefore cannot know the project root. The
    /// rubric's own `inputs:` frontmatter is read at that same point, which is why `inputs` starts
    /// empty rather than being filled from a path this call cannot yet resolve.
    pub fn rubric(name: impl Into<String>, path_md: impl Into<PathBuf>) -> Evaluator {
        Evaluator::declared(name, EvaluatorKind::Llm { path: path_md.into(), inputs: vec![] })
    }

    /// A SCRIPT evaluator: any executable whose stdout is the evaluation JSON. Cheap, deterministic, no
    /// model call. `path_sh` is resolved like [`Self::rubric`]'s.
    pub fn script(name: impl Into<String>, path_sh: impl Into<PathBuf>) -> Evaluator {
        Evaluator::declared(name, EvaluatorKind::Script { path: path_sh.into() })
    }

    /// A NATIVE evaluator: a Rust closure over a [`EvaluatorCtx`]. See [`EvaluatorKind::Native`] for what it is
    /// and is not justified on.
    pub fn native(
        name: impl Into<String>,
        f: impl Fn(&EvaluatorCtx<'_>) -> Evaluation + Send + Sync + 'static,
    ) -> Evaluator {
        Evaluator::declared(name, EvaluatorKind::Native { f: Arc::new(f) })
    }

    /// A METRIC evaluator: one number from the session's shared `swe-metrics measure` report, held to
    /// the spec's threshold — `Evaluator::metric("cc_p95", MetricEvaluator::new("complexity.cyclomatic")
    /// .stat(Stat::P95).tool("lizard").max(10.0))`. Needs `swe-metrics` on `PATH`.
    pub fn metric(name: impl Into<String>, spec: crate::metrics::MetricEvaluator) -> Evaluator {
        Evaluator::declared(name, EvaluatorKind::Metric(Box::new(spec)))
    }

    /// A SCORE evaluator: swe-metrics' quality score (0–100) of the session's shared report —
    /// `Evaluator::score("quality", ScoreEvaluator::new("swe-default", "2").min(80.0))`.
    pub fn score(name: impl Into<String>, spec: crate::metrics::ScoreEvaluator) -> Evaluator {
        Evaluator::declared(name, EvaluatorKind::Score(Box::new(spec)))
    }

    /// A COMMAND evaluator: met when the shell command exits 0 —
    /// `Evaluator::command("tests", CommandEvaluator::new("pytest -q").path([".venv/bin"]))`. Its output's last lines are the
    /// rationale, so no wrapper script is needed.
    pub fn command(name: impl Into<String>, spec: CommandEvaluator) -> Evaluator {
        Evaluator::declared(name, EvaluatorKind::Command(Box::new(spec)))
    }

    /// This evaluator with the marks of its `evaluators:` block, if it has one.
    pub fn marked_by(self, block: Option<&crate::core::config::EvaluatorOverride>) -> Evaluator {
        match block {
            Some(b) => b.marked(self),
            None => self,
        }
    }

    /// Make this evaluator OBSERVE-ONLY: it runs and is recorded, but never decides (see [`Evaluator::observe`]'s field). Use it
    /// to calibrate a new evaluator against real work, then drop the call to enforce it.
    pub fn observe(mut self) -> Evaluator {
        self.observe = true;
        self
    }

    /// Make this evaluator YIELD after `n` unmet evaluations (see [`Evaluator::yield_after`]'s field): it decides its atom for
    /// the first `n` (or until an evaluation repeats), then its unmet evaluation counts like an observe-only one, and the
    /// shortfall is left to the humans.
    pub fn yield_after(mut self, n: u32) -> Evaluator {
        self.yield_after = Some(YieldAfter::new(n));
        self
    }

    /// Make this evaluator a INLINE EVALUATOR too (at most [`Inline::DEFAULT_BLOCKS`] blocks per session): it also runs when the
    /// worker tries to stop, and an evaluator not met sends the agent back to work in the same session. A script or a
    /// command evaluator, with Claude Code as the agent. The attempt still runs it: an inline evaluator is a nudge, never the contract.
    pub fn inline(mut self) -> Evaluator {
        self.inline.get_or_insert_with(Inline::default);
        self
    }

    /// A INLINE EVALUATOR that blocks a session's stop at most `n` times ([`Evaluator::inline`]).
    pub fn max_blocks(mut self, n: u32) -> Evaluator {
        self.inline = Some(Inline { max_blocks: n });
        self
    }

    /// Override the run-level `evaluator.timeout` for this evaluator alone — `.timeout(45 * 60)` for a load
    /// test the 300s default would kill.
    pub fn timeout(mut self, secs: u64) -> Evaluator {
        self.timeout = Some(secs);
        self
    }

    /// The AGENT this rubric evaluator asks, instead of the run's ruler — a reviewer that is not the worker's
    /// agent. Its model is then that agent's default evaluator model unless [`Evaluator::model`] names one.
    /// `Agent::Custom` is refused when the evaluator runs (the ruler is resolved by name).
    pub fn agent(mut self, agent: crate::driver::Agent) -> Evaluator {
        self.ruler.get_or_insert_with(EvaluatorRuler::default).agent = Some(agent.name().to_string());
        self
    }

    /// The MODEL this rubric evaluator asks, instead of the run's `evaluator_model`.
    pub fn model(mut self, model: impl Into<String>) -> Evaluator {
        self.ruler.get_or_insert_with(EvaluatorRuler::default).model = Some(model.into());
        self
    }

    /// The reasoning EFFORT of this rubric evaluator's call (the run's ruler calls with none).
    pub fn effort(mut self, effort: crate::driver::Effort) -> Evaluator {
        self.ruler.get_or_insert_with(EvaluatorRuler::default).effort = effort.as_str().map(String::from);
        self
    }

    /// The shared body of the three constructors.
    ///
    /// `invariant`/`in_dod` are BOTH false, and that is correct rather than a gap: on the driver
    /// path nothing is declared to rlt (no `abort_if`, no `notify_if`, no `invariants`, no
    /// `until`), so there is no run-set and no DoD-set for an evaluator to be a member of. Evaluators are
    /// lazy and the driver asks.
    fn declared(name: impl Into<String>, kind: EvaluatorKind) -> Evaluator {
        Evaluator {
            name: name.into(),
            kind,
            invariant: false,
            in_dod: false,
            timeout: None,
            observe: false,
            yield_after: None,
            inline: None,
            ruler: None,
            state: Lifecycle::Pending,
            last_evaluation: None,
            ever_met: false,
        }
    }

    /// Fold a fresh evaluation into the evaluator's lifecycle state. Returns the new state.
    ///
    /// # A BROKEN EVALUATOR IS NOT A FAILING EVALUATOR
    /// An evaluation carrying `error` (spawn failure, timeout, garbage stdout — every
    /// [`Evaluation::failed`] path) is the evaluator saying *"I could not grade this"*, NOT *"this is not
    /// met"*. It therefore **never changes the lifecycle**: never a regression, never satisfies
    /// `until`, never marks an evaluator met. We record the evaluation (its `rationale` carries the error
    /// text) and leave `state`/`ever_met` exactly as they were. `any_evaluator_error` (see `core::stop`)
    /// is the front-door signal, and `abort_if: … OR any_evaluator_error` the explicit policy.
    pub fn apply(&mut self, evaluation: Evaluation) -> Lifecycle {
        if evaluation.error.is_some() {
            self.last_evaluation = Some(evaluation);
            return self.state;
        }
        let met = evaluation.met;
        let value = evaluation.value;
        self.last_evaluation = Some(evaluation);
        self.state = if met {
            self.ever_met = true;
            Lifecycle::Met
        } else if self.ever_met {
            // was met before, now not -> regression
            Lifecycle::Regressed
        } else if value.is_some_and(|v| v > 0.0) {
            // a measured value above 0 = partial progress. `None` (a binary/numberless evaluator) is not
            // progress — it stays Pending.
            Lifecycle::InProgress
        } else {
            Lifecycle::Pending
        };
        self.state
    }

    /// Whether its last evaluation in this run left it met (its lifecycle; [`Evaluator::met`] asks it now).
    pub fn is_met(&self) -> bool {
        self.state == Lifecycle::Met
    }

    pub fn regressed(&self) -> bool {
        self.state == Lifecycle::Regressed
    }

    /// The presentational goal-type, INFERRED from the evaluation (§7.1): an evaluator that emitted no
    /// number is `binary`; one with a `max` reads as `cardinal`; else `percentage`.
    pub fn type_str(&self) -> &'static str {
        match self.last_evaluation.as_ref() {
            Some(v) if v.value.is_none() => "binary",
            Some(v) if v.max.is_some() => "cardinal",
            Some(_) => "percentage",
            None => "binary",
        }
    }

    /// Compact one-line scoreboard representation.
    pub fn scoreboard_line(&self) -> String {
        let measure = match &self.last_evaluation {
            None => "—".to_string(),
            Some(v) if v.value.is_none() => if v.met { "yes".into() } else { "no".into() },
            Some(v) => format!("{:.0}/{:.0}", v.value.unwrap_or(0.0), v.max.unwrap_or(v.target)),
        };
        format!(
            "{} {:<18} {:<10} {}",
            self.state.glyph(),
            self.name,
            self.kind.tag(),
            measure
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔ The `with_` prefix is what makes this file COMPILE. A reader `value(&self)` beside a
    /// setter `value(self, f64)` is E0592 — Rust has no method overloading — so this test exists to
    /// pin the pair down: both names are used, at both arities, in one expression.
    #[test]
    fn the_readers_and_the_with_setters_coexist() {
        let v = Evaluation::binary(true).with_value(4.2).with_max(10.0).with_rationale("p99 4.2ms");
        assert!(v.met());
        assert_eq!(v.value(), Some(4.2));
        assert_eq!(v.max(), Some(10.0));
        assert_eq!(v.rationale(), "p99 4.2ms");
        assert!(v.evidence().is_empty());
        assert!(v.error().is_none());
    }

    /// A binary evaluator emits NO number, and `value_or` is the one place the fallback becomes a
    /// visible decision. `Some(0.0)` is a measured zero and must stay distinct from absent.
    #[test]
    fn a_binary_evaluation_has_no_number_and_a_measured_zero_is_not_absent() {
        let bare = Evaluation::binary(false);
        assert_eq!(bare.value(), None, "never a fabricated 0");
        assert_eq!(bare.value_or(85.0), 85.0, "the default is the caller's, not the library's");

        let zero = Evaluation::binary(false).with_value(0.0);
        assert_eq!(zero.value(), Some(0.0));
        assert_eq!(zero.value_or(85.0), 0.0, "a MEASURED zero wins over the fallback");
    }

    /// `scored(value, max)` means "met when the count reaches its denominator".
    #[test]
    fn scored_is_met_when_the_value_reaches_its_max() {
        assert!(!Evaluation::scored(7.0, 10.0).met());
        assert!(Evaluation::scored(10.0, 10.0).met());
        assert!(Evaluation::scored(11.0, 10.0).met());
        let v = Evaluation::scored(7.0, 10.0);
        assert_eq!((v.value(), v.max()), (Some(7.0), Some(10.0)));
        assert!(v.error().is_none(), "a scored evaluation is a graded one, not a broken one");
    }

    /// `failed` is the shipped constructor and must keep meaning "I could not grade this".
    #[test]
    fn a_failed_evaluation_still_carries_its_error_and_no_number() {
        let v = Evaluation::failed("spawn: no such file");
        assert!(!v.met());
        assert_eq!(v.value(), None);
        assert_eq!(v.error(), Some("spawn: no such file"));
    }

    /// The three driver constructors, and the one thing they must NOT do: join rlt's run-set.
    #[test]
    fn a_driver_evaluator_is_in_no_declared_set() {
        let evaluators = [
            Evaluator::rubric("survey_good", "rlt/evaluators/survey_good.md"),
            Evaluator::script("builds", "rlt/evaluators/build.sh"),
            Evaluator::native("p99_ok", |_| Evaluation::binary(true)),
        ];
        for j in &evaluators {
            assert!(!j.in_dod, "`{}` must not join the DoD-set — nothing is declared to rlt here", j.name);
            assert!(!j.invariant, "`{}` must not become an invariant", j.name);
            assert_eq!(j.state, Lifecycle::Pending);
            assert_eq!(j.timeout, None, "absent = the run-level evaluator.timeout");
        }
        let tags: Vec<_> = evaluators.iter().map(|j| j.kind.tag()).collect();
        assert_eq!(tags, ["llm", "script", "native"]);
    }

    /// A per-evaluator timeout overrides the 300s run default — a 40-minute load test needs it.
    #[test]
    fn timeout_is_a_consuming_setter() {
        let load = Evaluator::script("load_ok", "rlt/evaluators/loadtest.sh").timeout(45 * 60);
        assert_eq!(load.timeout, Some(2700));
    }

    /// `Evaluator` derives `Clone`, and that derive is load-bearing (snapshot/restore_goal_state clone
    /// the whole evaluator set every attempt). A native evaluator's closure must survive it — which is why the
    /// body is an `Arc` and not a `Box`.
    #[test]
    fn a_native_evaluator_survives_the_clone_the_attempt_depends_on() {
        let j = Evaluator::native("always", |_| Evaluation::binary(true).with_rationale("yes"));
        let copy = j.clone();
        let EvaluatorKind::Native { f } = &copy.kind else { panic!("kind survives the clone") };
        // the closure is callable through the clone.
        let src = FixedSource(Evaluation::binary(false));
        let ctx = EvaluatorCtx::new(&src, 1, "worker", Path::new("."), String::new(), std::env::temp_dir());
        let v = f(&ctx);
        assert!(v.met() && v.rationale() == "yes");
    }

    /// An evaluation store that answers every evaluator the same way — enough to build a `EvaluatorCtx`.
    struct FixedSource(Evaluation);
    impl EvaluatorSource for FixedSource {
        fn evaluation_for(&self, _j: &Evaluator) -> Evaluation {
            self.0.clone()
        }
    }

    /// The ctx's ten readers, and the two that are easy to get wrong: `value` never fabricates a
    /// `0`, and `diff` is the string the CALLER captured, not a fresh read.
    #[test]
    fn the_ctx_reads_its_source_the_ledger_and_the_tree() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("VERSION"), "1.2.3").unwrap();
        let src = FixedSource(Evaluation::binary(true).with_value(7.0));
        let ctx =
            EvaluatorCtx::new(&src, 4, "implement", tmp.path(), "diff --git a/x".into(), std::env::temp_dir());
        let other = Evaluator::script("builds", "rlt/evaluators/build.sh");

        assert!(ctx.met(&other));
        assert_eq!(ctx.value(&other), Some(7.0));
        assert_eq!(ctx.evaluation(&other).value(), Some(7.0));
        assert_eq!(ctx.session(), 4);
        assert_eq!(ctx.atom(), "implement");
        assert_eq!(ctx.dir(), tmp.path());
        assert_eq!(ctx.read("VERSION").unwrap(), "1.2.3");
        assert!(ctx.read("nope.txt").is_err(), "a missing file is an Err, never an empty string");
        assert_eq!(ctx.diff(), "diff --git a/x");

        // no ledger yet ⇒ honestly no history, never a crash.
        assert!(ctx.previous(&other).is_none());
        assert!(ctx.history(&other, 5).is_empty());

        // …and a binary evaluation still reports NO number through the ctx.
        let bare = FixedSource(Evaluation::binary(true));
        let ctx = EvaluatorCtx::new(&bare, 1, "s", tmp.path(), String::new(), std::env::temp_dir());
        assert_eq!(ctx.value(&other), None, "never a fabricated 0");
    }

    /// `previous` is the last LANDED evaluation and `history` is every row — the distinction the attempt
    /// depends on. A rolled-back row describes code that does not exist, so it must not be "before".
    #[test]
    fn previous_reads_landed_rows_only_while_history_reads_them_all() {
        use crate::core::evaluations::{append, Outcome};
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        append(d, None, "baseline", &[("cov".into(), Evaluation::scored(10.0, 100.0))], Outcome::Baseline).unwrap();
        append(d, Some(1), "w", &[("cov".into(), Evaluation::scored(50.0, 100.0))], Outcome::Merged).unwrap();
        append(d, Some(2), "w", &[("cov".into(), Evaluation::scored(20.0, 100.0))], Outcome::RolledBack).unwrap();

        let src = FixedSource(Evaluation::binary(false));
        let ctx = EvaluatorCtx::new(&src, 3, "w", d, String::new(), std::env::temp_dir());
        let cov = Evaluator::script("cov", "rlt/evaluators/cov.sh");

        assert_eq!(ctx.previous(&cov).and_then(|v| v.value()), Some(50.0), "the rolled-back 20 never landed");
        let series: Vec<_> = ctx.history(&cov, 10).iter().filter_map(|v| v.value()).collect();
        assert_eq!(series, [10.0, 50.0, 20.0], "history is every row, OLDEST first — the series `no_shrink` reads");
        assert_eq!(ctx.history(&cov, 2).len(), 2, "…and `n` takes the most recent");
    }

    /// `EvaluatorKind`'s `Debug` is hand-written (an `Arc<dyn Fn>` has none). It must still print
    /// something useful for the two file-backed kinds — the dashboard and every `{:?}` in a log
    /// went through the derive before.
    #[test]
    fn the_hand_written_debug_still_names_the_paths() {
        let s = format!("{:?}", Evaluator::script("builds", "rlt/evaluators/build.sh").kind);
        assert!(s.contains("Script") && s.contains("build.sh"), "got: {s}");
        let l = format!("{:?}", Evaluator::rubric("good", "rlt/evaluators/good.md").kind);
        assert!(l.contains("Llm") && l.contains("good.md"), "got: {l}");
        let n = format!("{:?}", Evaluator::native("n", |_| Evaluation::binary(true)).kind);
        assert!(n.contains("Native"), "got: {n}");
    }
}
