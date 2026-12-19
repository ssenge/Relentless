//! A workflow file: the run-level settings and `workflow:`, THE term. One form for every workflow; which engine runs it
//! is decided by the term's shape when it is lowered (`to_loop`, `to_process`), and a key the chosen engine can't run is
//! refused there, located. Every struct refuses an unknown key.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use super::atoms::{AgentAtom, Invariant};
use super::node::Workflow;
use crate::core::config::{ContextDir, EvaluatorOverride, Hooks, IsolationPolicy, Limits, Memory, NotifyCfg, SessionIsolation,
                          Summary, Watchdog};
use crate::workflow::process::format::{Dirs, QualitySpec, RepairSpec, RunSpec, UiSpec};
use crate::workflow::process::settings::{Critic, Role};

/// The whole file.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowFile {
    /// the roles the atoms run as: inline (`worker: { agent, model, effort }`) or `{ file, names }` from the project
    #[serde(default)]
    pub roles: Option<crate::workflow::RolesSpec>,
    /// the evaluators' run settings
    #[serde(default)]
    pub evaluator: EvaluatorSpec,
    /// evaluators declared here (a `metric:`, `score:`, `command:` or `template:`), or a file evaluator's settings, by name
    #[serde(default)]
    pub evaluators: BTreeMap<String, EvaluatorOverride>,
    /// inherited by every agent atom
    #[serde(default)]
    pub defaults: AtomDefaults,
    /// named agent atoms: a term names one by its name
    #[serde(default)]
    pub atoms: BTreeMap<String, AgentAtom>,
    /// what must keep holding over the whole run
    #[serde(default)]
    pub invariant: Invariant,
    /// what looks for a failed atom's cause, and repairs it or re-enters the run
    #[serde(default)]
    pub repair: Option<RepairSpec>,
    /// give up (exit 3) when this condition holds
    #[serde(default)]
    pub abort_if: Option<String>,
    /// run `notify.cmd` when this condition holds, and go on
    #[serde(default)]
    pub notify_if: Option<String>,
    /// how a notification is delivered
    #[serde(default)]
    pub notify: Option<NotifyCfg>,
    /// the run's ceilings: tokens, cost, sessions, wall and work time
    #[serde(default)]
    pub limits: Option<Limits>,
    /// named evaluator lists, for the aggregates of a condition (`count_met(quality) >= 2`)
    #[serde(default)]
    pub groups: BTreeMap<String, Vec<String>>,
    /// how many earlier sessions `oscillating` looks back over
    #[serde(default)]
    pub oscillation_window: Option<usize>,
    /// merge work only when something improved
    #[serde(default)]
    pub merge_requires_improvement: bool,
    /// what the workflow takes from outside it (globs: a human's files, the project as it is): what an atom may read
    /// before any atom writes it (`rlt check` holds every declared `reads` to these and to the `writes` before it)
    #[serde(default)]
    pub inputs: Vec<String>,
    /// the modules the workflow imports from (folders with a `module.yaml`, relative to the file): its direct dependencies
    #[serde(default)]
    pub modules: Vec<String>,
    /// THE term: what the run does
    #[serde(default)]
    pub workflow: Option<Workflow>,

    /// agent CLIs of your own, by name
    #[serde(default)]
    pub agents: BTreeMap<String, crate::backend::command::CommandSpec>,
    /// the least free disk space the run needs (`10GB`, `5%` or `false`)
    #[serde(default)]
    pub min_free_disk: Option<crate::os::disk::Floor>,
    /// working memory between sessions (STATE.md, wiki, summary)
    #[serde(default)]
    pub memory: Option<Memory>,

    // the loop engine's run settings
    #[serde(default)]
    pub heartbeat_secs: Option<u64>,
    #[serde(default)]
    pub watchdog: Option<Watchdog>,
    #[serde(default)]
    pub ratelimit_backoff_secs: Option<u64>,
    #[serde(default)]
    pub ratelimit_min_gap_secs: Option<u64>,
    #[serde(default)]
    pub hooks: Option<Hooks>,
    #[serde(default)]
    pub prompt_includes: Vec<String>,
    #[serde(default)]
    pub summary: Option<Summary>,
    #[serde(default)]
    pub session_isolation: Option<SessionIsolation>,
    /// the standing project-instructions file the brief points at (default `rlt/RLT.md`)
    #[serde(default)]
    pub instructions: Option<String>,
    /// read-only directories from outside the project
    #[serde(default)]
    pub context: Vec<ContextDir>,
    /// what crosses into a confined run beyond its tier
    #[serde(default)]
    pub isolation_policy: Option<IsolationPolicy>,

    // the process runner's run settings
    /// `{{ name }}` values for prompts, rubrics and every string of the file
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// a YAML map of more variables, beside the file; `vars` wins on a name both have
    #[serde(default)]
    pub vars_file: Option<String>,
    /// where prompts and rubrics are by convention
    #[serde(default)]
    pub dirs: Option<Dirs>,
    /// the project's settings file and the run's own settings
    #[serde(default)]
    pub settings: Option<RunSettings>,
    /// the operator's own plugins, hooks and connectors in the workers' sessions
    #[serde(default)]
    pub user_settings: bool,
    /// the keys of the operator's settings `env` block the Claude workers and evaluators get
    #[serde(default)]
    pub user_env: Option<crate::backend::user_env::UserEnv>,
    /// one tiny call with the worker's agent before the first atom (default true)
    #[serde(default)]
    pub preflight: Option<bool>,
    /// how the run goes about its atoms: history, briefs, notes, hooks, …
    #[serde(default)]
    pub run: Option<RunSpec>,
    /// named write-deny lists, referenced by name in `deny:` lists
    #[serde(default)]
    pub deny: BTreeMap<String, Vec<String>>,
    /// how the tool tries of a `choice` run
    #[serde(default)]
    pub tools: Option<ToolsSpec>,
    /// what `rlt serve --process` shows and offers beyond rlt's own report
    #[serde(default)]
    pub ui: Option<UiSpec>,
}

/// The evaluators' run settings (`evaluator:`).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvaluatorSpec {
    /// every evaluator's time limit, seconds (default 300 on the loop engine, 3600 on the process runner)
    #[serde(default)]
    pub timeout: Option<u64>,
    /// the most evidence (MiB) copied into `rlt/private/evidence/` in one run
    #[serde(default)]
    pub evidence_max_mb: Option<u64>,
    /// the image evaluators run in when an atom runs in a container
    #[serde(default)]
    pub image: Option<String>,
}

/// What every agent atom inherits; an atom's own key wins.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AtomDefaults {
    pub worker_args: Option<Vec<String>>,
    pub state: Option<String>,
    pub retry: Option<crate::retry::RetrySetting>,
    pub timeout: Option<crate::retry::Dur>,
    pub role_prompt: Option<String>,
    pub role_prompt_file: Option<String>,
    pub isolation: Option<crate::isolation::Isolation>,
    pub image: Option<String>,
    pub worker: Option<Role>,
    pub critic: Option<Critic>,
    /// the most rounds of work until an atom's postcondition holds
    pub max: Option<usize>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
    pub tools: Option<Vec<String>>,
    pub first: Option<String>,
    pub note: Option<String>,
}

/// The run's own settings over the project's settings file (`settings:`).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunSettings {
    /// the project's settings file (in the project); absent: none
    #[serde(default)]
    pub project: Option<String>,
    /// keys of the project's file that rlt tolerates and ignores
    #[serde(default)]
    pub extra_keys: Vec<String>,
    /// ids of atoms or phases kept in the order but not run; the project's list replaces it
    #[serde(default)]
    pub skip: Option<Vec<String>>,
    /// the code-quality floor of the atoms marked `quality: true`
    #[serde(default)]
    pub quality: QualitySpec,
    /// size names a try may use, mapped to models
    #[serde(default)]
    pub models: BTreeMap<String, String>,
}

/// How a tool try runs (`tools:`).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolsSpec {
    /// the command of a tool try: `{{ item }}` the unit, `{tool}` the tool
    pub run: String,
    /// what a tool try may change: committed after it
    #[serde(default)]
    pub commits: Vec<String>,
    /// the tools a decider may pick, besides the project's `managed` ones
    #[serde(default)]
    pub available: Vec<String>,
}
