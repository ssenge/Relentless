//! The process file's format (A-37): phases of steps, each step one of a closed set of kinds. The types only;
//! `check` validates what serde can't, `number` computes the numbers and `run` runs it. Every struct refuses
//! an unknown key, so a typo is an error at startup, never a silently ignored setting.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::settings::{Role, StepSettings};

/// The whole file.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// `{{ name }}` values for prompts, rubrics and every string of the file
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// a YAML map of more variables, in the process home; `vars` wins on a name both have
    #[serde(default)]
    pub vars_file: Option<String>,
    /// the roles: the worker's and the critic's agent, model and effort, inline or from a file in the project
    #[serde(default)]
    pub roles: Option<crate::workflow::RolesSpec>,
    /// where prompts and rubrics are by convention
    #[serde(default)]
    pub dirs: Dirs,
    #[serde(default)]
    pub settings: ProcessSettings,
    /// working memory between sessions (rlt's STATE.md, wiki, summary): off by default for a process
    #[serde(default)]
    pub memory: ProcessMemory,
    /// the operator's own plugins, hooks and connectors in the workers' sessions: off by default
    #[serde(default)]
    pub user_settings: bool,
    /// the keys of the operator's settings `env` block the Claude workers and evaluators get without loading the rest of
    /// those settings: `false` (none, the default), `true` (every key) or a list of key names; the environment of rlt
    /// itself wins over the file
    #[serde(default)]
    pub user_env: crate::backend::user_env::UserEnv,
    /// one tiny call with the worker's agent and model before the first step, so an unreachable agent stops the run
    /// with its cause before any work (default true)
    #[serde(default = "default_on")]
    pub preflight: bool,
    /// `annotate` (record a regression, keep the work) or `rollback`
    #[serde(default = "default_annotate")]
    pub on_regression: String,
    /// the evaluators' run-level settings
    #[serde(default)]
    pub evaluator: ProcessEvaluator,
    /// the least free disk space the run needs (`10GB`, `5%` or `false`); below it the run stops, and resumes
    #[serde(default)]
    pub min_free_disk: Option<crate::os::disk::Floor>,
    /// agent CLIs of your own, by name (the generic command harness); a role or a step's worker names one as its agent
    #[serde(default)]
    pub agents: BTreeMap<String, crate::backend::command::CommandSpec>,
    #[serde(default)]
    pub run: RunSpec,
    /// named write-deny lists, referenced by name in `deny:` lists
    #[serde(default)]
    pub deny: BTreeMap<String, Vec<String>>,
    /// declared evaluators (A-38): a `metric:` or `score:` over swe-metrics, or a `command:` met by its exit code, by
    /// name; a step's `evaluators` and the hooks files name them as `{ evaluator: <name> }`
    #[serde(default)]
    pub evaluators: BTreeMap<String, crate::core::config::EvaluatorOverride>,
    #[serde(default)]
    pub repair: Option<RepairSpec>,
    #[serde(default)]
    pub ladder: Option<LadderSpec>,
    /// what `rlt serve --process` shows and offers beyond rlt's own report
    #[serde(default)]
    pub ui: Option<UiSpec>,
    pub phases: Vec<Phase>,
}

/// The web UI's parts of the process: the form that makes a new project, and the command that adds the process's own
/// facts to the run report.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UiSpec {
    #[serde(default)]
    pub new_project: Option<NewProject>,
    /// a command run in the project with the project's path and the report's kind (`map`, `profile`) as arguments and
    /// the report's JSON on stdin; it prints `{"steps": {<step id>: {<key>: <value>}}, "run": {<key>: <value>}}`, which
    /// rlt merges into each step's `extra` and the report's `extra`
    #[serde(default)]
    pub overlay: Option<String>,
    /// the live map: the code the run reads and the code it writes, as two graphs lit by what the agents touch
    #[serde(default)]
    pub map: Option<MapSpec>,
    /// the process's own look, kept in a file of its own: the name, accent colour and logo the pages wear
    #[serde(default)]
    pub brand: Option<BrandRef>,
}

/// Where the process's look is: a file beside the process file (`brand.yaml`, a [`BrandSpec`]).
#[derive(Debug, Clone, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrandRef {
    /// the brand file, relative to the process file
    pub file: String,
}

/// The content of a brand file: how the pages of a process look. rlt's own look is the default; a process that belongs
/// to someone wears theirs.
#[derive(Debug, Clone, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrandSpec {
    /// the name beside the logo, and the page's title
    pub name: String,
    /// the accent colour of links, buttons and highlights, as `#rrggbb`
    pub accent: String,
    /// the darker accent behind a primary button, as `#rrggbb`; the accent itself when left out
    #[serde(default)]
    pub accent_dim: Option<String>,
    /// an image file (png, svg, jpg, webp), relative to the brand file, at most 512 KB
    #[serde(default)]
    pub logo: Option<String>,
}

/// The map page's two sides, as folders of the project (a `{{ name }}` is filled in as everywhere in the file).
#[derive(Debug, Clone, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MapSpec {
    /// the folders of the code the run reads: the left graph
    #[serde(default)]
    pub before: Vec<String>,
    /// the folders of the code the run writes: the right graph, which starts empty
    #[serde(default)]
    pub after: Vec<String>,
    /// what the two graphs are called on the page (default: "before" and "after")
    #[serde(default)]
    pub before_name: Option<String>,
    #[serde(default)]
    pub after_name: Option<String>,
    /// a command run in the project with its path as the argument; it prints `[{"before": "<path>", "after": "<path>"}]`,
    /// the files of the left that each file of the right replaces
    #[serde(default)]
    pub trace: Option<String>,
    /// show the code an agent reads and writes beside the graphs (default); `false` shows only that it did
    #[serde(default = "MapSpec::peek_default")]
    pub peek: bool,
}

impl MapSpec {
    fn peek_default() -> bool {
        true
    }
}

/// The new-project form: its fields, and the command that makes the project from them before rlt starts its run.
#[derive(Debug, Clone, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewProject {
    /// run with the new project's path as its argument and each field as `RLT_FIELD_<NAME>` (upper case) in its
    /// environment; it creates the folder
    pub command: String,
    #[serde(default)]
    pub fields: Vec<Field>,
}

/// One field of the new-project form.
#[derive(Debug, Clone, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Field {
    /// letters, digits and `_`
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub required: bool,
    /// `text` (the default), `textarea` or `select`
    #[serde(default)]
    pub kind: Option<String>,
    /// a `select`'s choices
    #[serde(default)]
    pub options: Vec<String>,
}

/// Where a step's prompt and its rubric are unless it names them (relative to the process home).
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dirs {
    #[serde(default = "Dirs::prompts")]
    pub prompts: String,
    #[serde(default = "Dirs::reviews")]
    pub reviews: String,
}

impl Dirs {
    fn prompts() -> String {
        "prompts".into()
    }
    fn reviews() -> String {
        "evaluators".into()
    }
}

impl Default for Dirs {
    fn default() -> Dirs {
        Dirs { prompts: Dirs::prompts(), reviews: Dirs::reviews() }
    }
}

/// The process's own settings: defaults under the project's file.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessSettings {
    /// the project's overlay file (in the project); absent: none
    #[serde(default)]
    pub project: Option<String>,
    /// keys of the project's file that rlt tolerates and ignores
    #[serde(default)]
    pub extra_keys: Vec<String>,
    #[serde(default)]
    pub defaults: StepSettings,
    /// ids of phases or steps kept in the order but not run; the project's list replaces it
    #[serde(default)]
    pub skip: Option<Vec<String>>,
    #[serde(default)]
    pub quality: QualitySpec,
    /// size names a ladder tier may use, mapped to models
    #[serde(default)]
    pub models: BTreeMap<String, String>,
}

/// The code-quality floor of the steps marked `quality: true`.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QualitySpec {
    pub definition: Option<String>,
    pub version: Option<String>,
    pub min: Option<f64>,
    /// the workers' guideline: a file with `{min}`, `{definition}`, `{version}`, `{since}`, `{reports}` filled in
    pub guide: Option<String>,
    /// a command that reads the build's reports the score reads
    pub reports: Option<String>,
    /// the folder whose changed files are scored
    pub scope: Option<String>,
}

/// A process's `memory:` (the loop's spelling; a process takes only `enabled`).
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessMemory {
    #[serde(default)]
    pub enabled: bool,
}

/// A process's `evaluator:` (the loop's spelling; a process takes only `timeout`).
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessEvaluator {
    /// an evaluator's time limit, seconds
    #[serde(default = "default_timeout")]
    pub timeout: u64,
}

impl Default for ProcessEvaluator {
    fn default() -> ProcessEvaluator {
        ProcessEvaluator { timeout: default_timeout() }
    }
}

fn default_annotate() -> String {
    "annotate".into()
}
fn default_timeout() -> u64 {
    3600
}
fn default_on() -> bool {
    true
}

/// How the run goes about its steps.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunSpec {
    /// the step history, relative to the project
    pub history: Option<String>,
    /// files `--reset` never takes back
    #[serde(default)]
    pub own: Vec<String>,
    /// commands before rlt opens the project, every run; their last stdout line is logged
    #[serde(default)]
    pub start: Vec<String>,
    /// a file in the project with `switched_off: { <id>: <why> }`, written by a step
    pub config: Option<String>,
    /// a file whose change drops every step's base and the kept results of the run before
    pub bases_reset_when_changed: Option<String>,
    pub system_prompt: Option<super::standing::Text>,
    #[serde(default)]
    pub brief: BriefSpec,
    /// the critic's scope section, with `{{ outputs }}` filled in
    pub critic_scope: Option<super::standing::Text>,
    /// a notes file between steps (A-38): each step reads it first and writes its own section `## <step id>` of at most five
    /// lines at the end; rlt's brief section says so and checks the length after the step
    pub notes: Option<String>,
    /// the file the reviewers' open points are kept in until the next gate
    pub open_points: Option<String>,
    /// end processes a step left running
    #[serde(default)]
    pub leftovers: bool,
    #[serde(default)]
    pub evaluator_cache: Option<EvaluatorCache>,
    #[serde(default)]
    pub hooks: Option<HooksSpec>,
    /// a command whose stdout is appended to an auto-approval's record entry
    pub auto_note: Option<String>,
    /// check the inputs and outputs the steps declare (A-38): before a step, every input an earlier step of this run
    /// declares as an output exists; after it, every output it declares exists
    #[serde(default)]
    pub declared: bool,
    /// commit what the project folder holds (the inputs a human filled in) on a branch before the run (A-38), so
    /// every run names the inputs it used and its results land on top of them
    #[serde(default)]
    pub commit_inputs: Option<CommitInputs>,
    /// folders in which a script a step wrote or changed must be able to run (A-38): a `#!` file executable, a shell
    /// script parsing
    #[serde(default)]
    pub scripts_runnable: Vec<String>,
}

/// Where and how the run's inputs are committed.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommitInputs {
    #[serde(default = "CommitInputs::branch")]
    pub branch: String,
    #[serde(default = "CommitInputs::message")]
    pub message: String,
}

impl CommitInputs {
    fn branch() -> String {
        "main".into()
    }
    fn message() -> String {
        "Inputs at run start".into()
    }
}

/// The standing sections of every agent's brief and the small inputs put into it.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BriefSpec {
    /// a section for steps that share the machine with other runs: own temp folder, end only what you started
    #[serde(default)]
    pub shared_machine: bool,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub inputs: Option<InputsSpec>,
}

/// Which small input files go into a brief, and how much of them.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputsSpec {
    /// files every brief gets when they exist
    #[serde(default)]
    pub always: Vec<String>,
    #[serde(default = "InputsSpec::max_file")]
    pub max_file: usize,
    #[serde(default = "InputsSpec::max_all")]
    pub max_all: usize,
}

impl InputsSpec {
    fn max_file() -> usize {
        16_000
    }
    fn max_all() -> usize {
        48_000
    }
}

/// A script check's evaluation cache: a met evaluation is reused on the same content within a run.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvaluatorCache {
    /// files whose changes don't change what a check reads (a worker's notes)
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// Hook files: the process's and the project's.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HooksSpec {
    pub process: Option<String>,
    pub project: Option<String>,
}

/// The repair: what looks for a failed step's cause.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepairSpec {
    /// rlt's default (the goal, how to find the cause, the answer's form), or a file that replaces it, or `{ append: <file> }`
    pub prompt: Option<super::standing::Text>,
    /// re-entries and repairs per failed step
    #[serde(default = "RepairSpec::max")]
    pub max: u32,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub sections: Vec<Section>,
    /// proposals that go ahead without a human
    #[serde(default)]
    pub trust: Vec<Trust>,
    /// commands run like a step's checks after a repair in place that met the failed step: `RLT_STEP` (the failed step's
    /// id) and `RLT_FIX_BASE` (the commit before the repair) are set; an unmet evaluation rejects the repair
    #[serde(default)]
    pub checks: Vec<String>,
}

impl RepairSpec {
    fn max() -> u32 {
        3
    }
}

/// A rule over the repair's proposals: a failure in `failed_in` (a phase or step id) that re-enters `reenter`.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Trust {
    pub failed_in: String,
    pub reenter: String,
    /// failed steps the rule leaves out
    #[serde(default)]
    pub except: Vec<String>,
}

/// How a ladder's tool tiers run.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LadderSpec {
    /// the command of a tool tier: `{{ item }}` the unit, `{tool}` the tier's tool
    pub tool_run: String,
    /// what a tool tier may change: committed after it (the paths that exist)
    #[serde(default)]
    pub tool_commits: Vec<String>,
    /// the tools a decider may pick, besides the project's `managed` ones
    #[serde(default)]
    pub tools: Vec<String>,
}

/// A phase: a named run of steps.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Phase {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub pre: Vec<String>,
    #[serde(default)]
    pub post: Vec<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
    pub steps: Vec<Step>,
}

/// The kinds of step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Script,
    Agent,
    Gate,
    Each,
    /// different steps at once: every child runs as a lane, in a worktree of its own (`parallel:` is optional)
    Parallel,
    Exam,
    Outside,
    Planned,
}

impl Kind {
    /// Whether the step only holds others (`each`, `parallel`): it has no number, and its children are what runs.
    pub fn is_container(self) -> bool {
        matches!(self, Kind::Each | Kind::Parallel)
    }
}

/// A step. One struct for every kind: `check` refuses a key that doesn't fit the step's kind.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// a command, or commands that must all be met; unmet: the step is skipped
    #[serde(default)]
    pub when: Option<OneOrMany>,
    /// write-deny entries: names of top-level `deny:` lists, or globs
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub pre: Vec<String>,
    #[serde(default)]
    pub post: Vec<String>,
    #[serde(default)]
    pub settings: Option<StepSettings>,
    /// a text for the repair's brief when this step fails
    #[serde(default)]
    pub constraints: Option<String>,
    /// free-form, ignored by rlt, handed through by `--list` (descriptions for docs and slides)
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
    // script
    #[serde(default)]
    pub run: Option<String>,
    // agent
    #[serde(default)]
    pub prompt: Option<String>,
    /// the evaluators the step must meet: scripts, or declared ones by name (`checks` is the key's old name, still read)
    #[serde(default, rename = "evaluators", alias = "checks")]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub review: Option<Review>,
    #[serde(default)]
    pub repairs: Option<usize>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub quality: bool,
    /// run once when the step finally fails, before the repair
    #[serde(default)]
    pub on_fail: Option<String>,
    // gate
    #[serde(default)]
    pub prepare: Option<String>,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub go_live: bool,
    // each
    #[serde(default)]
    pub items: Option<Items>,
    /// run the items as lanes
    #[serde(default)]
    pub parallel: Option<Parallel>,
    #[serde(default)]
    pub steps: Vec<Step>,
    // exam
    #[serde(default)]
    pub examinee: Option<Worker>,
    #[serde(default)]
    pub answers: Option<String>,
    #[serde(default)]
    pub grader: Option<String>,
    #[serde(default)]
    pub repairer: Option<Worker>,
    #[serde(default)]
    pub rounds: Option<usize>,
    #[serde(default)]
    pub fresh: Vec<String>,
    #[serde(default)]
    pub findings_ids: Option<FindingsIds>,
    #[serde(default)]
    pub dispute: Option<Dispute>,
}

/// One command or several.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    /// The commands, in order.
    pub fn all(&self) -> Vec<&str> {
        match self {
            OneOrMany::One(c) => vec![c.as_str()],
            OneOrMany::Many(cs) => cs.iter().map(String::as_str).collect(),
        }
    }
}

/// A script check: a command, or a command with a name and a condition.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Check {
    Command(String),
    /// an evaluator the process file declares under `evaluators:`
    Declared(DeclaredCheck),
    Full(CheckSpec),
}

/// A check that names a declared evaluator: `{ evaluator: <name> }`, optionally `when: last` inside an `each`.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeclaredCheck {
    pub evaluator: String,
    pub when: Option<String>,
    /// observe only: it runs and is recorded, but never decides
    #[serde(default)]
    pub observe: bool,
    /// yield: it decides its step for its first `yield_after` unmet evaluations, then counts like an observe-only check and
    /// its shortfall goes to the next gate's open points
    #[serde(default)]
    pub yield_after: Option<u32>,
    /// an inline evaluator too: `true`, or `{ max_blocks: n }`
    #[serde(default)]
    pub inline: Option<crate::core::config::InlineSel>,
}

/// A check with more than its command.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    pub run: String,
    pub name: Option<String>,
    /// `last`: only the last item's instance of an `each` runs it
    pub when: Option<String>,
    /// observe only: it runs and is recorded, but never decides
    #[serde(default)]
    pub observe: bool,
    /// yield: it decides its step for its first `yield_after` unmet evaluations, then counts like an observe-only check and
    /// its shortfall goes to the next gate's open points
    #[serde(default)]
    pub yield_after: Option<u32>,
    /// an inline evaluator too: `true`, or `{ max_blocks: n }`
    #[serde(default)]
    pub inline: Option<crate::core::config::InlineSel>,
}

impl Check {
    /// The command of a check that runs one; none for a declared evaluator.
    pub fn command(&self) -> Option<&str> {
        match self {
            Check::Command(c) => Some(c),
            Check::Declared(_) => None,
            Check::Full(f) => Some(&f.run),
        }
    }
    /// The declared evaluator a check names, if it does.
    pub fn evaluator(&self) -> Option<&str> {
        match self {
            Check::Declared(d) => Some(&d.evaluator),
            _ => None,
        }
    }
    pub fn name(&self) -> Option<&str> {
        match self {
            Check::Full(f) => f.name.as_deref(),
            _ => None,
        }
    }
    /// The marks this check puts on its evaluator: observe-only, and the inline evaluator it asks for.
    pub fn marks(&self) -> (bool, Option<crate::core::model::Inline>) {
        let (observe, inline) = match self {
            Check::Command(_) => return (false, None),
            Check::Declared(d) => (d.observe, d.inline.as_ref()),
            Check::Full(f) => (f.observe, f.inline.as_ref()),
        };
        (observe, inline.and_then(crate::core::config::InlineSel::inline))
    }
    /// The number of unmet evaluations this check decides its step with before it yields, if it yields.
    pub fn yield_after(&self) -> Option<u32> {
        match self {
            Check::Command(_) => None,
            Check::Declared(d) => d.yield_after,
            Check::Full(f) => f.yield_after,
        }
    }
    /// `evaluator` with the marks this check puts on it.
    pub fn marked(&self, mut evaluator: crate::core::model::Evaluator) -> crate::core::model::Evaluator {
        let (observe, inline) = self.marks();
        evaluator.observe |= observe;
        evaluator.inline = inline.or(evaluator.inline);
        evaluator.yield_after = self.yield_after().map(crate::core::model::YieldAfter::new).or(evaluator.yield_after);
        evaluator
    }
    pub fn last_only(&self) -> bool {
        matches!(self, Check::Full(CheckSpec { when: Some(w), .. }) | Check::Declared(DeclaredCheck { when: Some(w), .. }) if w == "last")
    }
}

/// The critic's rubric: `true` for the conventional file, else its path.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Review {
    On(bool),
    File(String),
}

/// A section of a brief: a text, a file's text or a command's output; exactly one.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub text: Option<String>,
    pub file: Option<String>,
    pub run: Option<String>,
}

/// Where a lane runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// a thread of this process, in a linked worktree (the default)
    #[default]
    Local,
    /// a container: the reference image runs `rlt lane` on a clone of the project mounted into it
    Container,
    /// another machine over ssh
    Ssh,
    /// your own launcher: four commands
    Command,
}

/// Where the lanes of a parallel `each` run (`parallel.target`). A lane that doesn't run in this process works on a standalone
/// clone of the project that is shipped there and fetched back; see `docs/WORKFLOW_FILES.md`, "Where lanes run".
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(default)]
    pub kind: TargetKind,
    /// container: the image (default `rlt-<agent of the first worker>`: build it with `rlt images build`)
    pub image: Option<String>,
    /// container: `--network` of the container (default: the engine's)
    pub network: Option<String>,
    /// ssh: the host
    pub host: Option<String>,
    /// ssh: the user (default: ssh's)
    pub user: Option<String>,
    /// ssh: the folder on the host the lanes live under
    pub dir: Option<String>,
    /// ssh: the `rlt` binary on the host (default `rlt`)
    pub rlt: Option<String>,
    /// environment variables of this process passed to the lane (by name; their values travel in a file of mode 0600, never
    /// in a command line)
    #[serde(default)]
    pub pass_env: Vec<String>,
    /// ssh: more options of the `ssh` command
    #[serde(default)]
    pub ssh_options: Vec<String>,
    /// command: starts the lane, detached, and returns; `{lane_dir}` holds the lane's clone with its spec
    pub launch: Option<String>,
    /// command: exits 0 when the lane has ended, 1 while it runs
    pub poll: Option<String>,
    /// command: ends the lane
    pub kill: Option<String>,
    /// command: brings the lane's clone back into `{lane_dir}` when it has ended
    pub fetch: Option<String>,
}

/// An `each` that runs its items at once, as lanes: each in a linked worktree of its own, on a branch of its own, joined in
/// item order.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Parallel {
    /// how many lanes run at once (at least 1)
    pub max: usize,
    /// a failed lane ends the running ones and starts no more; off, the others finish
    #[serde(default)]
    pub fail_fast: bool,
    /// ignored or untracked paths copied into each lane's worktree (dependencies, build caches)
    #[serde(default)]
    pub seed: Vec<String>,
    /// where the lanes run (default: threads of this process)
    #[serde(default)]
    pub target: Target,
}

/// Where an `each` takes its items from.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Items {
    pub file: String,
    /// the key holding the order: a list of item keys
    pub list: Option<String>,
    /// the key holding the items (maps); default `units`
    pub items: Option<String>,
    /// the field of an item that is its key; default `id`
    pub key: Option<String>,
}

/// A worker of an exam: its prompt, sections and write limits.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Worker {
    pub prompt: String,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub deny: Vec<String>,
}

/// How an exam's rounds are told apart: the ids an evaluation names in these lists of a file.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingsIds {
    pub file: String,
    pub lists: Vec<String>,
}

/// A dispute of the repairer's: the step it sends the run back to, once.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dispute {
    pub reenter: String,
}

/// The roles a step may set, for a convenience of other modules.
pub type Roles = BTreeMap<String, Role>;

impl Process {
    /// Parses a process file's text.
    pub fn parse(text: &str) -> anyhow::Result<Process> {
        Ok(serde_yaml::from_str(text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file parses with its defaults; a typo is refused by name, and so are the removed `version:` and `rlt:`.
    #[test]
    fn a_process_parses_and_a_typo_is_refused() {
        let text = "phases:\n- id: a\n  name: A\n  steps:\n  - { id: s, name: S, kind: script, run: x.sh }\n";
        let p = Process::parse(text).unwrap();
        assert_eq!((p.phases[0].steps[0].kind, p.dirs.prompts.as_str(), p.evaluator.timeout), (Kind::Script, "prompts", 3600));
        assert!(!p.memory.enabled && p.preflight && p.on_regression == "annotate");
        let err = Process::parse(&text.replace("run:", "runn:")).unwrap_err().to_string();
        assert!(err.contains("runn"), "{err}");
        for gone in ["version: 1\n", "rlt: { memory: true }\n"] {
            assert!(Process::parse(&format!("{gone}{text}")).is_err(), "{gone}");
        }
    }

    /// The run settings sit at the top level, spelled as a loop spells them; a process's `memory:` and `evaluator:` take
    /// only `enabled` and `timeout`; `roles:` takes the inline form too.
    #[test]
    fn the_run_settings_are_top_level_keys() {
        let text = "memory: { enabled: true }\nevaluator: { timeout: 60 }\nmin_free_disk: false\nuser_settings: true\n\
                    preflight: false\non_regression: rollback\nagents: {}\nroles: { worker: { agent: claude }, critic: { agent: codex } }\n\
                    phases: []\n";
        let p = Process::parse(text).unwrap();
        assert!(p.memory.enabled && p.user_settings && !p.preflight && p.on_regression == "rollback");
        assert_eq!(p.evaluator.timeout, 60);
        assert_eq!(p.roles.unwrap().names(), ["critic", "worker"]);
        assert!(Process::parse("memory: { enabled: true, max_kb: 9 }\nphases: []\n").is_err(), "a process's memory takes only `enabled`");
        assert!(Process::parse("evaluator: { timeout: 1, agent: claude }\nphases: []\n").is_err(), "and its evaluator only `timeout`");
    }

    /// The forms of `when`, `evaluators` and `review`.
    #[test]
    fn the_short_forms_parse() {
        let step: Step = serde_yaml::from_str("{ id: s, name: S, kind: agent, when: [a, b], review: true, \
            evaluators: [x.sh, { run: y.sh, when: last }] }").unwrap();
        assert_eq!(step.when.unwrap().all(), ["a", "b"]);
        assert!(matches!(step.review, Some(Review::On(true))));
        assert!(!step.checks[0].last_only() && step.checks[1].last_only() && step.checks[1].command() == Some("y.sh"));
        let one: Step = serde_yaml::from_str("{ id: s, name: S, kind: script, when: x, review: evaluators/r.md }").unwrap();
        assert_eq!(one.when.unwrap().all(), ["x"]);
    }

    /// `checks` is the old name of a step's `evaluators`: a file that still says it parses to the same step.
    #[test]
    fn checks_is_still_read_as_evaluators() {
        let old: Step = serde_yaml::from_str("{ id: s, name: S, kind: agent, checks: [x.sh] }").unwrap();
        let new: Step = serde_yaml::from_str("{ id: s, name: S, kind: agent, evaluators: [x.sh] }").unwrap();
        assert_eq!((old.checks.len(), new.checks.len()), (1, 1));
        assert!(serde_yaml::from_str::<Step>("{ id: s, name: S, kind: agent, evaluators: [x.sh], checks: [y.sh] }").is_err(), "both is a duplicate");
    }

    /// A check names a declared evaluator, alone or with `when: last`; an unknown key of it is refused.
    #[test]
    fn a_check_can_name_a_declared_evaluator() {
        let step: Step = serde_yaml::from_str("{ id: s, name: S, kind: agent, evaluators: [{ evaluator: tests }, { evaluator: p, when: last }] }").unwrap();
        assert_eq!((step.checks[0].evaluator(), step.checks[0].command()), (Some("tests"), None));
        assert!(step.checks[1].last_only() && !step.checks[0].last_only());
        assert!(serde_yaml::from_str::<Step>("{ id: s, name: S, kind: agent, evaluators: [{ evaluator: t, run: x }] }").is_err());
    }
}
