//! The atoms of a workflow term: an agent's work, a script, a human's gate, a condition made true outside the run, an
//! exam, and a skipped place. Each carries its [`Contract`] (precondition, postcondition, invariant, reads, writes) as
//! keys of its own body, so a typo is refused by name. Which keys an engine can run is the lowering's business
//! (`to_loop`, `to_process`), never the parser's.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use super::node::Condition;
use crate::workflow::process::format::{Check, Dispute, FindingsIds, Review, Section, Worker};
use crate::workflow::process::settings::{Critic, Role};

/// What an atom promises: what must hold before it, what holds after it (its evaluators), what it keeps, what it
/// reads and what it writes.
#[derive(Debug, Clone, Default)]
pub struct Contract {
    pub precondition: Vec<Condition>,
    pub postcondition: Vec<Check>,
    pub invariant: Option<Invariant>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
}

impl Contract {
    /// This contract with `condition` (the condition language: `tests_pass AND lint_clean`) added to its precondition.
    pub fn pre(mut self, condition: impl Into<String>) -> Contract {
        self.precondition.push(Condition(condition.into()));
        self
    }

    /// This contract with `check` added to its postcondition: an evaluator's name (one given to the run, or a file of
    /// `rlt/evaluators/`), else a command that is met when it exits 0.
    pub fn post(mut self, check: impl Into<String>) -> Contract {
        self.postcondition.push(Check::Command(check.into()));
        self
    }
}

/// What must keep holding: evaluators that stay met, numbers that must not get worse, no regression of what was met,
/// and paths nobody changes.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Invariant {
    /// evaluators that must STAY met once met
    #[serde(default)]
    pub conditions: Vec<String>,
    /// numeric no-regression per evaluator: `{ cc: { direction: down, tolerance: 0.5 } }`
    #[serde(default)]
    pub ratchet: BTreeMap<String, crate::core::ratchet::RatchetCfg>,
    /// roll back work that makes a met evaluator unmet (the loop's default: yes; a process's: annotate)
    #[serde(default)]
    pub no_regression: Option<bool>,
    /// project-relative globs every atom may read and none may change
    #[serde(default)]
    pub protected: Vec<String>,
}

/// An agent's work: a fresh session of its role's agent, verified by its postcondition, up to `max` rounds.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentAtom {
    /// the atom's id (in a seq of phases; a named atom's id is its name)
    pub id: Option<String>,
    /// what the views call it
    pub name: Option<String>,
    /// conditions that must hold before it runs
    #[serde(default)]
    pub precondition: Vec<Condition>,
    /// what must hold after it: an evaluator by name, a script with its arguments, or `{ run | evaluator, … }`
    #[serde(default)]
    pub postcondition: Vec<Check>,
    /// what it must keep: `{ protected: [globs] }`
    pub invariant: Option<Invariant>,
    /// what it reads (git pathspecs); none: everything
    pub reads: Option<Vec<String>>,
    /// what it writes
    pub writes: Option<Vec<String>>,
    /// the most rounds of work until its postcondition holds
    pub max: Option<usize>,
    /// the role it runs as (a name under `roles:`)
    pub role: Option<String>,
    /// its worker's agent, model and effort
    pub worker: Option<Role>,
    /// its critic: `false`, `true` or a role
    pub critic: Option<Critic>,
    /// its task, as text
    pub prompt: Option<String>,
    /// its task, from a file
    pub prompt_file: Option<String>,
    /// the role's framing, as text
    pub role_prompt: Option<String>,
    /// the role's framing, from a file
    pub role_prompt_file: Option<String>,
    /// the critic's rubric: `true` for the conventional file, or its path
    pub review: Option<Review>,
    /// more sections of its brief
    #[serde(default)]
    pub sections: Vec<Section>,
    /// what it may change, in words
    pub constraints: Option<String>,
    /// what a human tells it for every run
    pub note: Option<String>,
    /// its worker's tools, by its agent's names
    pub tools: Option<Vec<String>>,
    /// a command that does the work by libraries before the agent
    pub first: Option<String>,
    /// how a session that failed for no fault of the work is tried again
    pub retry: Option<crate::retry::RetrySetting>,
    /// the longest one try may run (`45m`)
    pub timeout: Option<crate::retry::Dur>,
    /// extra arguments of the agent CLI
    pub worker_args: Option<Vec<String>>,
    /// the forward state file
    pub state: Option<String>,
    /// its work stages: nothing is evaluated or merged after it
    #[serde(default)]
    pub stage_only: bool,
    /// `none`, `sandbox` or `container`
    pub isolation: Option<crate::isolation::Isolation>,
    /// the image of `isolation: container`
    pub image: Option<String>,
    /// paths it may read but not write
    #[serde(default)]
    pub readonly: Vec<String>,
    /// paths taken back out of `readonly`
    #[serde(default)]
    pub writable: Vec<String>,
    /// named write-deny lists or globs it may not change
    #[serde(default)]
    pub deny: Vec<String>,
    /// commands before it
    #[serde(default)]
    pub pre: Vec<String>,
    /// commands after it
    #[serde(default)]
    pub post: Vec<String>,
    /// held to the code-quality floor
    #[serde(default)]
    pub quality: bool,
    /// a command run when it fails
    pub on_fail: Option<String>,
    /// what the views show of it
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
}

/// A command run in the project.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScriptAtom {
    pub id: Option<String>,
    pub name: Option<String>,
    /// the command, from the workflow file's folder
    pub run: Option<String>,
    #[serde(default)]
    pub precondition: Vec<Condition>,
    #[serde(default)]
    pub postcondition: Vec<Check>,
    pub invariant: Option<Invariant>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub pre: Vec<String>,
    #[serde(default)]
    pub post: Vec<String>,
    pub constraints: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
}

/// A human's decision: a document to read and a question to answer.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GateAtom {
    pub id: Option<String>,
    pub name: Option<String>,
    /// the question asked
    pub question: Option<String>,
    /// the document the human reads
    pub doc: Option<String>,
    /// a command that writes the document
    pub prepare: Option<String>,
    /// the atom whose work a "no" sends back
    pub owner: Option<String>,
    /// the run's work goes live at a yes
    #[serde(default)]
    pub go_live: bool,
    #[serde(default)]
    pub precondition: Vec<Condition>,
    #[serde(default)]
    pub postcondition: Vec<Check>,
    pub invariant: Option<Invariant>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub pre: Vec<String>,
    #[serde(default)]
    pub post: Vec<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
}

/// A condition a human makes true outside the run; the run records it and goes on.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConditionAtom {
    pub id: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    pub precondition: Vec<Condition>,
    #[serde(default)]
    pub postcondition: Vec<Check>,
    pub invariant: Option<Invariant>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
    #[serde(default)]
    pub pre: Vec<String>,
    #[serde(default)]
    pub post: Vec<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
}

/// An exam: an examinee answers questions about the work, a grader grades, a repairer repairs, `rounds` times.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExamAtom {
    pub id: Option<String>,
    pub name: Option<String>,
    pub examinee: Option<Worker>,
    pub answers: Option<String>,
    pub grader: Option<String>,
    pub repairer: Option<Worker>,
    pub rounds: Option<usize>,
    #[serde(default)]
    pub fresh: Vec<String>,
    pub findings_ids: Option<FindingsIds>,
    pub dispute: Option<Dispute>,
    /// the most rounds of repair until its postcondition holds
    pub max: Option<usize>,
    #[serde(default)]
    pub precondition: Vec<Condition>,
    #[serde(default)]
    pub postcondition: Vec<Check>,
    pub invariant: Option<Invariant>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
    pub worker: Option<Role>,
    pub critic: Option<Critic>,
    pub retry: Option<crate::retry::RetrySetting>,
    pub timeout: Option<crate::retry::Dur>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub pre: Vec<String>,
    #[serde(default)]
    pub post: Vec<String>,
    pub constraints: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
}

/// A place kept in the order but not run (planned work).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkipAtom {
    pub id: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
}

/// The [`Contract`] of each atom that has one.
macro_rules! contract {
    ($($t:ty),*) => {$(
        impl $t {
            /// The atom's contract, as its keys say it.
            pub fn contract(&self) -> Contract {
                Contract { precondition: self.precondition.clone(), postcondition: self.postcondition.clone(),
                           invariant: self.invariant.clone(), reads: self.reads.clone(), writes: self.writes.clone() }
            }
        }
    )*};
}
contract!(AgentAtom, ScriptAtom, GateAtom, ConditionAtom, ExamAtom);

impl AgentAtom {
    /// The keys this atom sets, as the file spells them.
    pub fn keys(&self) -> Vec<&'static str> {
        let on = [("id", self.id.is_some()), ("name", self.name.is_some()), ("precondition", !self.precondition.is_empty()),
                  ("postcondition", !self.postcondition.is_empty()), ("invariant", self.invariant.is_some()),
                  ("reads", self.reads.is_some()), ("writes", self.writes.is_some()), ("max", self.max.is_some()),
                  ("role", self.role.is_some()), ("worker", self.worker.is_some()), ("critic", self.critic.is_some()),
                  ("prompt", self.prompt.is_some()), ("prompt_file", self.prompt_file.is_some()),
                  ("role_prompt", self.role_prompt.is_some()), ("role_prompt_file", self.role_prompt_file.is_some()),
                  ("review", self.review.is_some()), ("sections", !self.sections.is_empty()),
                  ("constraints", self.constraints.is_some()), ("note", self.note.is_some()), ("tools", self.tools.is_some()),
                  ("first", self.first.is_some()), ("retry", self.retry.is_some()), ("timeout", self.timeout.is_some()),
                  ("worker_args", self.worker_args.is_some()), ("state", self.state.is_some()), ("stage_only", self.stage_only),
                  ("isolation", self.isolation.is_some()), ("image", self.image.is_some()), ("readonly", !self.readonly.is_empty()),
                  ("writable", !self.writable.is_empty()), ("deny", !self.deny.is_empty()), ("pre", !self.pre.is_empty()),
                  ("post", !self.post.is_empty()), ("quality", self.quality), ("on_fail", self.on_fail.is_some()),
                  ("meta", self.meta.is_some())];
        on.iter().filter(|(_, set)| *set).map(|(k, _)| *k).collect()
    }
}
