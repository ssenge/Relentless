//! The loop engine's configuration: what a workflow file of the loop shape (a top-level `until`) LOWERS to
//! ([`crate::workflow::term`]), and what a Rust driver builds in code. An evaluator IS a goal, resolved by name from disk.
//!
//! [`RelentlessConfig`] and its atom/sequence structs are lowering targets, not a file format: no file is parsed into
//! them. The blocks a workflow file spells the same (`limits`, `notify`, `hooks`, `watchdog`, `memory`, …) are
//! deserialized from the file, and `#[serde(deny_unknown_fields)]` is on EVERY one of them (§4.1): without it a stale
//! key is silently ignored — an autonomous loop whose spend ceiling is a decorative key.
//!
//! This module is the SHAPE: every struct, its `Default`, and the `default_*` helper fns (which must live beside the
//! structs that name them in `#[serde(default = "…")]`), plus [`ResolvedAtom`]. The `impl RelentlessConfig` behaviour (backends, atom resolution, load + env
//! overrides) lives in the `methods` submodule.

use crate::backend::{for_name, AgentBackend};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

mod methods;

/// The loop engine's configuration: a workflow file of the loop shape, lowered; or a Rust driver's.
#[derive(Debug, Clone)]
pub struct RelentlessConfig {
    /// The project's name — its folder's, set at load ([`Self::load`]); not a key of the file. Branch names, the run
    /// ledger and the dashboard are keyed on it.
    pub project: String,

    /// The roles the atoms and the ruler run as, by name: inline (`worker: { agent, model, effort }`) or `{ file, names }`
    /// from the project. An atom names its `role:` (default `worker`); the ruler (rubric evaluators, the summarizer) is
    /// the role `ruler`. A role left out keeps rlt's default (claude; the ruler on its cheap model).
    pub roles: Option<crate::workflow::RolesSpec>,

    /// Inherited by EVERY atom; an atom may override any of these (§4).
    pub defaults: Defaults,

    /// THE RULER — a run-level, immutable block. Naming any of these keys in an atom body is a HARD
    /// ERROR (a grader that moves makes evaluations incomparable across cycles). This is what
    /// [`Self::ruler_backend`] reads.
    pub evaluator: EvaluatorCfg,

    /// PER-EVALUATOR config, keyed by evaluator NAME: a `timeout:` override, or an evaluator DECLARED here rather
    /// than as a file — a `metric:` or `score:` evaluator over swe-metrics. Singular `evaluator:` above is
    /// the ruler; plural `evaluators:` is this. See [`EvaluatorOverride`].
    pub evaluators: BTreeMap<String, EvaluatorOverride>,

    /// The atom palette. NAME → a body of overrides. The name is a user string literal; any key in
    /// the body other than the [`AtomBody`] fields (esp `evaluator_*`) is a HARD ERROR (deny_unknown).
    pub atoms: BTreeMap<String, AtomBody>,

    /// The repeating list of atoms + the run-level ceilings/DoD. `#[serde(default)]` because a
    /// workflow file may legitimately declare no term at all — that is a Rust-DRIVER project, whose
    /// atoms are `rlt.run(&s)` calls (BUILD.md §3.6).
    pub sequence: Sequence,

    // ---- top-level survivors (unchanged, §4.1) ----
    pub heartbeat_secs: u64,
    pub watchdog: Watchdog,
    /// Agent CLIs of your own, by name (the generic command harness): an atom names one as its `agent:`. See
    /// [`crate::backend::command`].
    pub agents: BTreeMap<String, crate::backend::command::CommandSpec>,
    pub ratelimit_backoff_secs: u64,
    /// The least free disk space a run needs, checked before each worker session and each round of evaluators: a size
    /// (`10GB`), a share (`5%`) or `false`. Below it the run stops (exit 7) and can be resumed. Default `10GB`.
    pub min_free_disk: crate::os::disk::Floor,
    /// The least time between a rate-limited attempt and the next one, in seconds (A-18.2). An
    /// early `rlt send wake` waits this out instead of hammering the provider. A robustness
    /// interval, not a limit: nothing about the run ends because of it.
    pub ratelimit_min_gap_secs: u64,
    pub memory: Memory,
    pub hooks: Hooks,
    pub prompt_includes: Vec<String>,
    pub summary: Summary,
    pub session_isolation: SessionIsolation,
    /// The standing project-instructions file the session brief POINTS AT, relative to the PROJECT
    /// dir. Default `rlt/RLT.md` — today's hardcoded path, now nameable.
    ///
    /// ⚠ rlt never reads its bytes. It checks `.exists()` and emits "Read `<path>`" into the brief;
    /// a file that is not there produces no pointer at all. That is what makes it safe for the file
    /// to be arbitrarily long — it never enters rlt's context budget.
    ///
    /// ADDITIVE, like `limits.wall_hours`: a config written before this key existed still parses.
    pub instructions: String,
    /// READ-ONLY context directories from outside the project — a knowledge base, reference
    /// material, another repository's docs. Each is readable and never writable by the worker and
    /// its evaluators; the brief lists them. rlt does not interpret their contents.
    ///
    /// Needs a confining tier on EVERY atom: under `none` nothing stops a write, so a run that
    /// names a context and has an unconfined atom is refused at startup ([`crate::isolation::context`]).
    pub context: Vec<ContextDir>,
    /// what crosses into a confined run beyond its tier: the credentials a container receives
    /// (`pass_env`, `credentials`). Run-level — every container of the run, evaluators included.
    pub isolation_policy: IsolationPolicy,
}

/// The run-level confinement policy (`isolation_policy:`).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IsolationPolicy {
    /// network EGRESS: `open` (the default — no policy) or `{ allow: [host[:port], …] }`, which
    /// confines every confined process of the run to those destinations through rlt's own proxy
    /// ([`crate::isolation::egress`]). Needs a tier that can enforce it on every atom (`container`
    /// anywhere, `sandbox` on macOS), and the agents' own API endpoints in the list.
    #[serde(default)]
    pub network: crate::isolation::egress::Network,
    /// environment variables passed INTO every container by NAME, when set in rlt's environment
    /// (a token an evaluator's tooling needs, a proxy setting). The value never appears on a command
    /// line, in a log, a ledger or the report. Each agent's own credential variables
    /// (`ANTHROPIC_API_KEY`, `CODEX_API_KEY`, …) are passed without being listed here.
    #[serde(default)]
    pub pass_env: Vec<String>,
    /// host files or directories mounted READ-ONLY into every container — under the container's
    /// `HOME` at their `~`-relative path when they live under `~`, else at the same absolute path.
    /// Each must exist. Each agent's own credential file (`~/.codex/auth.json`, Claude's
    /// `~/.claude/.credentials.json` on Linux) is mounted without being listed here.
    #[serde(default)]
    pub credentials: Vec<String>,
}

/// One read-only context directory (`context:` entry).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextDir {
    /// the directory: absolute, `~/`-relative, or relative to the PROJECT dir. It must exist, and it
    /// may not overlap the project (which also covers `rlt/private/`).
    pub path: String,
    /// a short name — `[a-z0-9][a-z0-9_-]*`, unique. Under `isolation: container` the directory is
    /// mounted read-only at `/context/<as>`; every confined process also gets `RLT_CONTEXT_<AS>`.
    #[serde(rename = "as")]
    pub name: String,
    /// only `ro` exists: a context is never writable. Spelled out so a config that says so is
    /// explicit, and so anything else is refused rather than read as "ro" anyway.
    #[serde(default)]
    pub mode: ContextMode,
}

/// How a context directory is mounted. Read-only is the only mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ContextMode {
    /// readable, never writable.
    #[default]
    Ro,
}

/// Values inherited by every atom (§4). An atom body overrides any of them.
#[derive(Debug, Clone)]
pub struct Defaults {
    /// the WORKER default agent: the role `worker`'s, filled at load — not a key of the file.
    pub agent: String,
    /// worker model (the role `worker`'s); `None` = the atom's backend default, resolved at USE time.
    pub model: Option<String>,
    /// thinking effort (the role `worker`'s); `None` = the backend default; `Some("")` = pass none.
    pub effort: Option<String>,
    /// the sandbox constraint — inheritable, so an operator sets it once (§4.1).
    pub worker_args: Vec<String>,
    /// the forward state file (`state/STATE.md`), resolved against `rlt/`; the AGENT writes it
    /// best-effort (§5.6). Under the gitignored `rlt/state/`, so a worker's forward advice survives
    /// a session rollback (the code attempt is thrown away, the advice about it is not).
    pub state: String,
    /// how a worker session that failed for no fault of the work is tried again ([`crate::retry`]): a policy or `false`;
    /// default three tries on transient failures, crashes and timeouts
    pub retry: Option<crate::retry::RetrySetting>,
    /// the longest one try of a worker session may run, e.g. `45m`; none by default
    pub timeout: Option<crate::retry::Dur>,
    /// the generic framing for this atom's ROLE (§4) — prepended as its own section above the
    /// atom's own `prompt:`. Config-driven, so a role like `reconsider`/`reviewer`/`tester` needs
    /// no Rust (this replaced the hardcoded `enum Role` red-team arm). `None` = no role section.
    pub role_prompt: Option<String>,
    /// [`Self::role_prompt`], read from a FILE at every session start (relative to `rlt/`, or
    /// absolute) — so an edit applies from the next session, and its hash lands in
    /// `rlt/private/prompts.jsonl`. An alternative to `role_prompt`: setting both is a startup error.
    pub role_prompt_file: Option<String>,
    /// blast-radius isolation (`none` | `sandbox` | `container`) — the jail around the worker
    /// (DIFFERENT from `session_isolation`, which protects the git history). Inheritable; an atom
    /// may override. `None` here = fall through to the [`crate::isolation::Isolation`] default (none).
    pub isolation: Option<crate::isolation::Isolation>,
    /// the base image an `isolation: container` atom runs in. Inheritable; ignored by every other
    /// tier. `None` = [`crate::isolation::DEFAULT_IMAGE`].
    pub image: Option<String>,
    /// PROTECTED PATHS: project-relative globs (`*`, `?`, `**`) every atom may read but never
    /// change — oracles, golden files, rule files, attempt config. See [`crate::protect`].
    ///
    /// An atom's own `write_deny` is ADDED to this list (union); nothing subtracts from it, so an atom
    /// can only be MORE restricted than the default. Enforced twice: by the kernel under
    /// `sandbox`/`container`, and on EVERY tier by the attempt's content-hash check, which rolls back a
    /// session that changed a covered path.
    pub write_deny: Vec<String>,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults {
            agent: default_agent(),
            model: None,
            effort: None,
            worker_args: vec![],
            state: default_state(),
            retry: None,
            timeout: None,
            role_prompt: None,
            role_prompt_file: None,
            isolation: None,
            image: None,
            write_deny: vec![],
        }
    }
}

/// THE RULER (§4): the backend that runs rubric evaluators and the summarizer. Run-level and immutable.
#[derive(Debug, Clone)]
pub struct EvaluatorCfg {
    /// the ruler's agent: the role `ruler`'s, filled at load — not a key of the file.
    pub agent: String,
    /// the role `ruler`'s model; `None` = the ruler's own cheap-model default, resolved at USE time.
    pub model: Option<String>,
    /// EVERY evaluator's timeout, script and LLM alike (seconds).
    pub timeout: u64,
    /// the most evidence (MiB) rlt copies into `rlt/private/evidence/` in ONE run. A disk bound,
    /// not a run limit: a file that does not fit is skipped and recorded, and the run goes on.
    pub evidence_max_mb: u64,
    /// the image every evaluator runs in when the run's strongest tier is `container` — script evaluators
    /// and the ruler's rubric evaluators alike. `None` = `defaults.image`, else the one image the container
    /// atoms share; several different ones with neither key set is refused (rlt will not guess
    /// which toolchain your evaluators need).
    pub image: Option<String>,
}

impl Default for EvaluatorCfg {
    fn default() -> Self {
        EvaluatorCfg {
            agent: default_agent(),
            model: None,
            timeout: default_evaluator_timeout(),
            evidence_max_mb: default_evidence_max_mb(),
            image: None,
        }
    }
}

/// PER-EVALUATOR config: NAME → `timeout:` (the YAML twin of
/// [`Evaluator::timeout`](crate::core::model::Evaluator::timeout)), and — for an evaluator that is not a file —
/// its DECLARATION: a `metric:` or a `score:` block with its `max:`/`min:` threshold
/// ([`crate::metrics`]), or a `command:` met by its exit code.
///
/// `timeout` survived the 2026-08-04 owner simplification that cut the evaluator-level `attempt:`/`when:`
/// because it is neither flow nor attempting: an evaluator that takes longer than the run-level 300s (a load
/// test, an e2e suite) simply DIES without it. A metric/score evaluator is declared here because it has
/// no script to put in `rlt/evaluators/` — the measuring is rlt's (one shared `swe-metrics measure` per
/// session), and only the selector and the threshold are the project's. Only evaluators needing
/// non-default config appear here, which is why the map is `#[serde(default)]` and usually absent.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvaluatorOverride {
    /// seconds. `None` = the run-level [`EvaluatorCfg::timeout`]. For a metric/score evaluator it bounds
    /// the shared measurement (and the scoring) the evaluator runs.
    #[serde(default)]
    pub timeout: Option<u64>,
    /// a METRIC evaluator: which number of the swe-metrics report it reads.
    #[serde(default)]
    pub metric: Option<crate::metrics::MetricSel>,
    /// a SCORE evaluator: swe-metrics' quality score by this scoring definition.
    #[serde(default)]
    pub score: Option<crate::metrics::ScoreSel>,
    /// met when the value is at most this (a metric or score evaluator only).
    #[serde(default)]
    pub max: Option<f64>,
    /// met when the value is at least this (a metric or score evaluator only).
    #[serde(default)]
    pub min: Option<f64>,
    /// a COMMAND evaluator: a shell command run in the project, met when it exits 0; the last lines of its output are the
    /// rationale.
    #[serde(default)]
    pub command: Option<String>,
    /// a command evaluator's `PATH` entries, in front of the rest (relative ones to the project).
    #[serde(default)]
    pub path: Vec<String>,
    /// a TEMPLATE evaluator (a workflow file's `evaluators:` only): a document filled in from a template.
    #[serde(default)]
    pub template: Option<TemplateSel>,
    /// OBSERVE-ONLY: the evaluator runs and is recorded, but never decides (it reads met), so a new one can be calibrated
    /// before it is enforced. See [`Evaluator::observe`](crate::core::model::Evaluator::observe).
    #[serde(default)]
    pub observe: bool,
    /// YIELD: decides its atom for its first `yield_after` unmet evaluations, then counts like an observe-only evaluator (at least 1).
    /// See [`Evaluator::yield_after`](crate::core::model::Evaluator::yield_after).
    #[serde(default)]
    pub yield_after: Option<u32>,
    /// INLINE EVALUATOR: also run when the worker tries to stop (Claude Code only), at most `max_blocks` times a session. `true`
    /// takes the default. See [`Evaluator::inline`](crate::core::model::Evaluator::inline).
    #[serde(default)]
    pub inline: Option<InlineSel>,
}

/// An evaluator's `inline:`: `true`, `false`, or `{ max_blocks: n }`.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum InlineSel {
    On(bool),
    Blocks(InlineBlocks),
}

/// `inline: { max_blocks: n }`.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InlineBlocks {
    pub max_blocks: u32,
}

impl InlineSel {
    /// The inline evaluator this says: none for `false`.
    pub fn inline(&self) -> Option<crate::core::model::Inline> {
        use crate::core::model::Inline;
        match self {
            InlineSel::On(true) => Some(Inline::default()),
            InlineSel::On(false) => None,
            InlineSel::Blocks(b) => Some(Inline { max_blocks: b.max_blocks }),
        }
    }
}

impl EvaluatorOverride {
    /// `evaluator` with this block's marks: observe-only, and an inline evaluator.
    pub fn marked(&self, mut evaluator: crate::core::model::Evaluator) -> crate::core::model::Evaluator {
        evaluator.observe |= self.observe;
        evaluator.yield_after = self.yield_after.map(crate::core::model::YieldAfter::new).or(evaluator.yield_after);
        evaluator.inline = self.inline.as_ref().and_then(InlineSel::inline).or(evaluator.inline);
        evaluator
    }
}

/// A template evaluator's document and template.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateSel {
    /// the document, relative to the project
    pub doc: String,
    /// the template, relative to the workflow file's folder
    pub from: String,
    /// a regex for the template's placeholders in the document (default `<…>`: `<[^<>\n]{1,120}>`)
    #[serde(default)]
    pub placeholder: Option<String>,
}

/// One atom's body — a bag of OVERRIDES over [`Defaults`], plus `prompt`/`stage_only` and the
/// per-atom isolation lists. The COMPLETE legal key list is:
///
/// ```text
/// role · worker_args · state · retry · timeout · role_prompt · role_prompt_file · prompt
/// prompt_file · stage_only · isolation · image · readonly · writable · write_deny
/// ```
///
/// Any other key is a HARD ERROR (deny_unknown), which is what makes naming an `evaluator_*` key in a
/// atom fail loudly instead of being silently ignored.
#[derive(Debug, Clone, Default)]
pub struct AtomBody {
    /// the role this atom's worker runs as (a name under `roles:`); `None` = `worker`.
    pub role: Option<String>,
    /// the atom's role's agent, filled at load when the role is not `worker` — not a key of the file.
    pub agent: Option<String>,
    /// the atom's role's model, filled at load.
    pub model: Option<String>,
    /// the atom's role's effort, filled at load.
    pub effort: Option<String>,
    pub worker_args: Option<Vec<String>>,
    pub state: Option<String>,
    /// this atom's retry policy (over `defaults.retry`)
    pub retry: Option<crate::retry::RetrySetting>,
    /// this atom's time limit per try (over `defaults.timeout`)
    pub timeout: Option<crate::retry::Dur>,
    /// generic ROLE framing for this atom (§4) — a config-driven section above `prompt:`. Overrides
    /// `defaults.role_prompt`; `None` inherits it.
    pub role_prompt: Option<String>,
    /// `role_prompt` from a file — see [`Defaults::role_prompt_file`]. Setting either of the pair on
    /// an atom overrides BOTH of the defaults' (an atom's file replaces the defaults' inline text).
    pub role_prompt_file: Option<String>,
    /// ADDITIVE to the composed prompt (§5.6), never replacing.
    pub prompt: Option<String>,
    /// `prompt` from a file (relative to `rlt/`, or absolute), read at every session start. An
    /// alternative to `prompt`: setting both is a startup error.
    pub prompt_file: Option<String>,
    /// no DoD evaluators run after this atom ⇒ nothing merges; the work STAGES (§5.7).
    pub stage_only: bool,
    /// blast-radius isolation for this atom (`none` | `sandbox` | `container`); overrides
    /// `defaults.isolation`. `None` inherits it. See [`crate::isolation::Isolation`].
    pub isolation: Option<crate::isolation::Isolation>,
    /// the base image for this atom under `isolation: container`; overrides `defaults.image`.
    pub image: Option<String>,
    /// project-relative paths this atom may READ but not WRITE — extra denies handed to the OS
    /// wrapper on top of the derived `rlt/private/` carve-out.
    ///
    /// ⚠ **Inert without a confining tier.** The deny list is delivered by the wrapper, and the
    /// wrapper only runs under `isolation: sandbox`/`container`; under the default `none` there is
    /// no mechanism to deliver it to and the atom can write every path listed. rlt warns; it does
    /// not silently pretend.
    pub readonly: Vec<String>,
    /// paths SUBTRACTED from [`Self::readonly`] — how an atom re-grants exactly one of the denies it
    /// would otherwise carry. Matching is exact on the normalised spelling
    /// ([`crate::isolation::normalize_path`]), so `rlt/evaluators` and `rlt/evaluators/` are one path.
    pub writable: Vec<String>,
    /// MORE protected paths for this atom, ADDED to `defaults.write_deny` (union). `writable:` never
    /// subtracts from these — see [`Defaults::write_deny`].
    pub write_deny: Vec<String>,
    /// its contract beyond the run's: pre- and postcondition, reads, writes, its own invariant ([`crate::core::contract`]).
    pub contract: crate::core::contract::AtomContract,
}

/// One entry of the loop's walk — an atom's name, or `{ until, max, do: <name> }` of the workflow term
/// ([`crate::workflow::term`] lowers it here). A lap dispatches EVERY entry, in order.
///
/// `until` needs `max`: an unbounded repetition is a run that cannot be reasoned about, and `limits:` is a
/// RUN-level ceiling, not a per-entry one. [`crate::assembly::assemble`] refuses anything else at startup.
#[derive(Debug, Clone)]
pub struct WalkEntry {
    /// the atom to dispatch — a key in `atoms:`.
    pub atom: String,
    /// repeat until this expression holds (the §5.3 `stop::` grammar), re-evaluated after each
    /// dispatch. Requires `max`.
    pub until: Option<String>,
    /// the ceiling on `until`'s repetition.
    pub max: Option<u32>,
}

/// The sequence: a repeating atom list + the run-level ceilings and Definition of Done. The
/// three ceilings (tokens, cost, sessions) are UNIFIED under one `limits:` block (§4.1) — previously
/// separate `budget:`/`cost:`/`max_sessions:` keys.
#[derive(Debug, Clone)]
pub struct Sequence {
    /// the entries, walked top to bottom and wrapped forever. EMPTY is legal and meaningful: it
    /// marks a Rust-driver project (BUILD.md §3.6), where the flow is the driver's own `for`/`if`.
    pub walk: Vec<WalkEntry>,
    /// the run-level ceilings — tokens (worker AND evaluator spend), dollars, sessions. Each null/absent
    /// = unlimited. The loop reads these into the `budget_total`/`cost_limit`/`max_sessions` fields
    /// that back the stable `over_budget`/`over_cost`/`over_iterations` grammar.
    pub limits: Limits,
    /// RENAME of the shipped `session_isolation.rollback_on_regression` (§5.7).
    pub gate_regressions: bool,
    /// evaluators that must STAY met.
    pub invariants: Vec<String>,
    /// the Definition of Done — success stop (exit 0). RENAME of `stop_when`.
    pub until: String,
    /// the giving-up guard (exit 3). RENAME of `halt_when`.
    pub abort_if: Option<String>,
    /// the NON-TERMINAL twin of `abort_if` (STUCK_NOTIFY §3): same grammar, but firing it runs
    /// `notify.cmd` and the loop KEEPS RUNNING. Absent ⇒ never notify on a live cycle.
    pub notify_if: Option<String>,
    /// how a notification is delivered. Valid WITHOUT `notify_if` — that is the "stop + notify"
    /// policy (ping only when `abort_if` halts, §8.5). Required WITH it (else nothing would fire).
    pub notify: Option<NotifyCfg>,
    /// the numeric RATCHET, keyed by evaluator NAME: that evaluator's `value` may not get worse than at the
    /// last kept attempt by more than its tolerance ([`crate::core::ratchet`]). A ratcheted evaluator joins
    /// the run-set (never the DoD-set); a regression is an attempt regression.
    pub ratchet: BTreeMap<String, crate::core::ratchet::RatchetCfg>,
    /// how many earlier verified sessions `oscillating` looks back over for an A→B→A repeat.
    pub oscillation_window: usize,
    /// named evaluator GROUPS, keyed by group name: the aggregates take one as a subset —
    /// `count_met(quality) >= 2` is "two of three" ([`crate::core::groups`]). Every member joins the
    /// run-set; a group named in `until` puts its members in the DoD-set too.
    pub groups: BTreeMap<String, Vec<String>>,
    /// merge a verified session only if something IMPROVED: a DoD-set evaluator went unmet→met (a `until`
    /// group: gained ground net), or a ratcheted value moved the good way by more than its
    /// tolerance. A session that improved nothing is not merged and is recorded `no_improvement` —
    /// not a regression (it never counts for `rollbacks`), but it does count for `stalled`.
    pub merge_requires_improvement: bool,
    /// where each entry of `steps` is in the workflow file (`workflow.do.seq[1]`), for the problems about it.
    pub paths: Vec<String>,
}

impl Sequence {
    /// Where entry `i` is in the workflow file.
    pub fn entry_path(&self, i: usize) -> String {
        self.paths.get(i).cloned().unwrap_or_else(|| format!("workflow.do.seq[{i}]"))
    }
}

impl Default for Sequence {
    fn default() -> Self {
        Sequence {
            walk: vec![],
            limits: Limits::default(),
            gate_regressions: default_true(),
            invariants: vec![],
            until: default_until(),
            abort_if: None,
            notify_if: None,
            notify: None,
            ratchet: BTreeMap::new(),
            oscillation_window: default_oscillation_window(),
            groups: BTreeMap::new(),
            merge_requires_improvement: false,
            paths: vec![],
        }
    }
}

/// The DRIVER's starting config — every key at exactly the value a workflow file that mentioned
/// nothing would deserialize to, with an EMPTY `sequence.atoms` (which is what marks a project as
/// driver-driven, BUILD.md §3.6) and an empty `project` for the caller to name.
///
/// The YAML path never reaches this: it always deserializes a real file. It exists because
/// `Relentless::open` must produce a config the builder chain can fill, and `RelentlessConfig::load` is the one
/// thing the driver path must NOT do — a stray workflow file in a driver project is IGNORED.
impl Default for RelentlessConfig {
    fn default() -> Self {
        RelentlessConfig {
            project: String::new(),
            roles: None,
            defaults: Defaults::default(),
            evaluator: EvaluatorCfg::default(),
            evaluators: BTreeMap::new(),
            atoms: BTreeMap::new(),
            sequence: Sequence::default(),
            heartbeat_secs: default_heartbeat(),
            watchdog: Watchdog::default(),
            agents: BTreeMap::new(),
            ratelimit_backoff_secs: default_backoff(),
            min_free_disk: crate::os::disk::Floor::default(),
            ratelimit_min_gap_secs: default_min_gap(),
            memory: Memory::default(),
            hooks: Hooks::default(),
            prompt_includes: vec![],
            summary: Summary::default(),
            session_isolation: SessionIsolation::default(),
            instructions: default_instructions(),
            context: vec![],
            isolation_policy: IsolationPolicy::default(),
        }
    }
}

/// Delivery for `notify_if` / an `abort_if` halt (STUCK_NOTIFY §5).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyCfg {
    /// shell commands, run exactly like a hook — best-effort, non-fatal, in the atom's jail. Each
    /// string may contain `{{reason}}` / `{{project}}` / `{{session}}` / `{{step}}`, which rlt
    /// substitutes SHELL-QUOTED (§12.4) — do not add quotes of your own around a placeholder.
    #[serde(default)]
    pub cmd: Vec<String>,
    /// debounce: minimum sessions between two `notify_if` fires. `0` = every qualifying cycle. The
    /// terminal `abort_if` ping ignores this (it happens once, at the end).
    #[serde(default = "default_cooldown")]
    pub cooldown_sessions: u32,
}

/// Per-session git isolation — MANDATORY, no master switch. The keep/rollback decision moved to
/// `sequence.gate_regressions`; only these three keys survive here (§4.1).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionIsolation {
    #[serde(default = "default_branch_prefix")]
    pub branch_prefix: String,
    #[serde(default)]
    pub base_branch: String,
    #[serde(default = "default_red_file")]
    pub red_file: String,
}

impl Default for SessionIsolation {
    fn default() -> Self {
        SessionIsolation {
            branch_prefix: default_branch_prefix(),
            base_branch: String::new(),
            red_file: default_red_file(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hooks {
    #[serde(default)]
    pub on_start: Vec<String>,
    #[serde(default)]
    pub on_session_start: Vec<String>,
    #[serde(default)]
    pub on_session_end: Vec<String>,
    #[serde(default)]
    pub on_stop: Vec<String>,
    #[serde(default)]
    pub background: Vec<String>,
}

/// LLM-summary settings. `model` is dropped (§4.1) — the summarizer runs on the RULER.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_summary_interval")]
    pub min_interval_secs: u64,
}

impl Default for Summary {
    fn default() -> Self {
        Summary { enabled: default_true(), min_interval_secs: default_summary_interval() }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Watchdog {
    #[serde(default = "default_wd_idle")]
    pub idle_secs: u64,
    #[serde(default = "default_wd_cpu")]
    pub cpu_grace: u64,
}

impl Default for Watchdog {
    fn default() -> Self {
        Watchdog { idle_secs: default_wd_idle(), cpu_grace: default_wd_cpu() }
    }
}

/// The run-level spend/iteration ceilings, unified (§4.1). Every field null/absent = unlimited. The
/// loop reads these into the StopContext/state.json `budget_total`/`cost_limit`/`max_sessions`
/// fields, which back the stable `over_budget`/`over_cost`/`over_iterations` grammar — the SOURCE of
/// those values moved here; the grammar terms and state.json field names did NOT change.
///
/// ONE struct, shared by both entry points: the YAML path reads it out of `sequence.limits:`, and a
/// Rust driver hands the same value to `Relentless::limits(..)`. That is why [`Limits::wall_hours`] is a
/// valid loop-file key even though only the driver path enforces it — a second, driver-only limits
/// struct would have to be kept in sync with this one forever, for no gain.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// output-token ceiling — WORKER *and* EVALUATOR spend (§5.6). null = unlimited. Backs `over_budget`.
    #[serde(default)]
    pub tokens: Option<u64>,
    /// dollar ceiling. null = unlimited. CLAUDE-only in practice (only it reports dollars). Backs `over_cost`.
    #[serde(default)]
    pub cost: Option<f64>,
    /// session cap. null = unlimited (was the old `max_sessions: 0` sentinel). Backs `over_iterations`.
    /// A non-zero `--max-sessions <n>` flag overrides it when passed (§4.1).
    #[serde(default)]
    pub sessions: Option<u32>,
    /// END-TO-END wall ceiling in **SECONDS**, human waiting INCLUDED. null = unlimited. A DEADLINE.
    ///
    /// ⚠ Replaces `wall_hours`, and the unit changed by 3600×. The old key is a HARD ERROR at
    /// startup rather than an alias, because the dangerous migration is the mechanical one:
    /// `wall_hours: 8` rewritten as `wall_time: 8` is a run that aborts after eight seconds.
    /// See [`super::reject_removed_keys`].
    ///
    /// It COEXISTS with the `wall_time` CONDITION term rather than replacing it —
    /// `wall_time >= 28800 OR stalled` is not expressible as a limit, so the term stays.
    #[serde(default)]
    pub wall_time: Option<f64>,
    /// EFFORT ceiling in **SECONDS**: `wall_time` minus time spent blocked on a human.
    /// null = unlimited.
    ///
    /// This is the ceiling a run with humans in it actually wants. Ceilings keep firing while a
    /// `gate_*` call is blocked (verified on the wire), so a question asked at 23:00 and answered at
    /// 08:00 burns nine hours of a `wall_time` that was meant to measure the agent's effort — and a
    /// healthy run dies because a person slept. See `internal/HUMAN_LOOP.md` §7.4.
    #[serde(default)]
    pub work_time: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_memory_max_kb")]
    pub max_kb: Option<u64>,
    #[serde(default = "default_memory_inject_kb")]
    pub inject_kb: Option<u64>,
}

impl Default for Memory {
    fn default() -> Self {
        Memory {
            enabled: default_true(),
            max_kb: default_memory_max_kb(),
            inject_kb: default_memory_inject_kb(),
        }
    }
}

// ---- defaults ----
fn default_agent() -> String {
    "claude".into()
}
fn default_state() -> String {
    "state/STATE.md".into()
}
fn default_instructions() -> String {
    format!("{}/RLT.md", crate::paths::CONFIG_DIR)
}
fn default_branch_prefix() -> String {
    "rlt".into()
}
fn default_red_file() -> String {
    ".rlt_red".into()
}
fn default_heartbeat() -> u64 {
    30
}
fn default_backoff() -> u64 {
    1800
}
fn default_min_gap() -> u64 {
    60
}
fn default_wd_idle() -> u64 {
    900
}
fn default_wd_cpu() -> u64 {
    180
}
fn default_until() -> String {
    "all_goals".into()
}
fn default_oscillation_window() -> usize {
    crate::core::ratchet::DEFAULT_OSCILLATION_WINDOW
}
fn default_cooldown() -> u32 {
    3
}
fn default_true() -> bool {
    true
}
fn default_evaluator_timeout() -> u64 {
    300
}
fn default_evidence_max_mb() -> u64 {
    crate::core::evidence::DEFAULT_MAX_MB
}
fn default_summary_interval() -> u64 {
    300
}
fn default_memory_max_kb() -> Option<u64> {
    Some(64)
}
fn default_memory_inject_kb() -> Option<u64> {
    Some(8)
}

/// An `Arc<dyn AgentBackend>` that is `Debug`.
///
/// The trait deliberately does NOT require `Debug` — that would be a tax on every backend author
/// for one line of formatting — so a bare `Arc<dyn AgentBackend>` field would kill [`ResolvedAtom`]'s
/// derive and force a hand-written 15-field `Debug` that a future field addition would silently
/// skip. One newtype with one `Debug` impl is cheaper and stays correct.
#[derive(Clone)]
pub struct CustomBackend(pub Arc<dyn AgentBackend>);

impl std::fmt::Debug for CustomBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CustomBackend({})", self.0.name())
    }
}

/// An atom body merged over [`Defaults`] — everything one worker session needs, resolved. The loop
/// builds one per atom at session-build time (§5.5). Agent/model/effort resolve against the STEP's
/// backend, not a process-wide one.
#[derive(Debug, Clone)]
pub struct ResolvedAtom {
    pub name: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub worker_args: Vec<String>,
    pub state: String,
    /// how a failed session is tried again; `None` = not at all
    pub retry: Option<crate::retry::Retry>,
    /// the longest one try may run, seconds; `None` = no limit
    pub timeout_secs: Option<u64>,
    /// this atom's sessions keep the working memory (forward state, wiki, memory log, summary).
    /// Always `true` on the YAML path, where `memory.enabled` governs the log run-wide; a driver
    /// atom sets it with `Atom::memory`.
    pub memory: bool,
    /// the agent session id this atom's sessions start from, and whether they fork it — already
    /// checked against the atom's agent (A-33). Always `None` on the YAML path.
    pub resume: Option<(String, bool)>,
    /// what is new for this attempt, for the opening message of a session that continues the atom's own
    /// (`Atom::news`). Always `None` on the YAML path, and for a fresh or forked session.
    pub news: Option<String>,
    /// whether the worker loads the operator's own agent settings (`Relentless::user_settings`). Always
    /// `true` on the YAML path.
    pub user_settings: bool,
    /// text the worker's agent adds to its system prompt (`Relentless::system_prompt`), only where it can.
    /// Always `None` on the YAML path.
    pub system_prompt: Option<String>,
    pub role_prompt: Option<String>,
    pub prompt: Option<String>,
    /// the file `role_prompt` is read from at session start (`core::prompts`), as written.
    pub role_prompt_file: Option<String>,
    /// the file `prompt` is read from at session start, as written.
    pub prompt_file: Option<String>,
    pub stage_only: bool,
    /// the inline evaluators of this atom beside the run-set's own (a driver atom's [`Atom::inline`](crate::driver::Atom::inline)).
    /// Always empty on the YAML path, where the run-set's inline evaluators apply.
    pub inline: Vec<crate::core::model::Evaluator>,
    /// resolved blast-radius isolation (atom over defaults, default none) — [`crate::isolation`].
    pub isolation: crate::isolation::Isolation,
    /// the base image for `isolation: container` (atom over defaults, else
    /// [`crate::isolation::DEFAULT_IMAGE`]). Inert on every other tier.
    pub image: String,
    /// paths this atom may read but not write — normalised, and already accumulated down its
    /// template chain on the driver path. See [`AtomBody::readonly`].
    pub readonly: Vec<String>,
    /// paths subtracted from [`Self::readonly`]. See [`AtomBody::writable`]; [`Self::denied`] is the
    /// resulting deny set.
    pub writable: Vec<String>,
    /// the protected paths: `defaults.write_deny ∪` this atom's own, normalised
    /// ([`crate::protect::union`]). Read by the kernel layer AND by the attempt check.
    pub write_deny: Vec<String>,
    /// the atom's contract beyond the run's, checked by the loop engine ([`crate::core::contract`]). Always empty on
    /// the driver path, where the interpreter checks a contract itself.
    pub contract: crate::core::contract::AtomContract,
    /// a backend the DRIVER implements itself (`Agent::Custom`), consulted by [`Self::backend`]
    /// BEFORE `backend::for_name`. Always `None` on the YAML path — `agent:` is a string there and
    /// an `Arc<dyn AgentBackend>` cannot be `Deserialize`, which is the documented break in the
    /// "one struct, two constructors" claim (BUILD.md §3.8).
    pub custom: Option<CustomBackend>,
}

impl ResolvedAtom {
    /// The backend this atom runs on — the driver's own [`CustomBackend`] first, else the named one.
    ///
    /// ⚠ The returned reference borrows `self` rather than being `&'static`: a custom backend lives
    /// in the atom, not in the binary's static data. Every shipped backend still coerces in.
    pub fn backend(&self) -> Result<&dyn AgentBackend> {
        match &self.custom {
            Some(b) => Ok(&*b.0),
            None => for_name(&self.agent),
        }
    }

    /// The backend a worker session runs on, owned so the session's stream-reader thread can hold it: the driver's own
    /// [`CustomBackend`] (shared) first, else the named shipped one.
    pub fn backend_ref(&self) -> Result<crate::backend::BackendRef> {
        match &self.custom {
            Some(b) => Ok(crate::backend::BackendRef::Shared(b.0.clone())),
            None => for_name(&self.agent).map(crate::backend::BackendRef::Static),
        }
    }

    /// The paths this atom may NOT write: `readonly` minus `writable`
    /// ([`crate::isolation::denied_paths`]). Handed to the wrapper as a SECOND argument beside its
    /// derived `rlt/private/` carve-out — never as a replacement for it.
    pub fn denied(&self) -> Vec<String> {
        crate::isolation::denied_paths(&self.readonly, &self.writable)
    }
    /// The worker model, resolved against the atom's backend. Absent = the backend's own default.
    pub fn model<'a>(&'a self, b: &dyn AgentBackend) -> &'a str {
        self.model.as_deref().unwrap_or_else(|| b.default_model())
    }
    /// The worker effort, same resolution. Empty = pass no effort flag.
    pub fn effort<'a>(&'a self, b: &dyn AgentBackend) -> &'a str {
        self.effort.as_deref().unwrap_or_else(|| b.default_effort())
    }
}

#[cfg(test)]
mod tests;
