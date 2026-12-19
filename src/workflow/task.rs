//! An agent step with its evaluators (A-26): what the worker does, the checks and the critic that evaluator it, the
//! repair rounds, a script that does what it can first, and what the step reads.

use super::roles::Role;
use crate::core::model::Evaluator;
use crate::driver::Atom;

/// An agent step for [`super::Flow::task`]: built with [`Task::new`] and the setters below.
#[derive(Clone)]
pub struct Task {
    /// the step's name in the flow (its key is the first word); none: the worker step's own name.
    pub name: Option<String>,
    /// the worker's step: its agent and task.
    pub step: Atom,
    /// sections the worker's brief gets after the task, which the critic doesn't see (inputs, house rules).
    pub sections: Vec<String>,
    /// script evaluators, in order: the first unmet one is the evaluation, and the critic runs only when all are met.
    pub checks: Vec<Evaluator>,
    /// the rubric evaluator that reviews the result after the checks.
    pub critic: Option<Evaluator>,
    /// what the critic gets below its rubric besides the worker's task: what it reviews and what it never raises.
    pub critic_context: String,
    /// repair rounds after the first session.
    pub repairs: usize,
    /// a script that does what it can before the worker (evaluation: met when nothing is left).
    pub first: Option<Evaluator>,
    /// what the step reads (git pathspecs): after a re-entry, none of them changed and its checks met, it is refreshed
    /// without a session; none: it reads everything, and always runs.
    pub inputs: Option<Vec<String>>,
    /// what the step writes (git pathspecs): changed by anyone since its result, it isn't refreshed.
    pub outputs: Option<Vec<String>>,
    /// an unmet end returns [`Outcome::Unmet`] to the caller, the work kept, instead of failing into the repair.
    pub climbs: bool,
    /// agents that discuss the task before the worker carries it out (A-36); none: no discussion.
    pub voices: Vec<Role>,
}

impl Task {
    /// The worker's step, with no evaluators, no repairs and nothing else.
    pub fn new(step: Atom) -> Task {
        Task { name: None, step, sections: vec![], checks: vec![], critic: None, critic_context: String::new(), repairs: 0,
               first: None, inputs: None, outputs: None, climbs: false, voices: vec![] }
    }

    /// The step's name in the flow, when it isn't the worker step's own (e.g. `"2.2 Derive goals"` for a
    /// worker step named after its role).
    pub fn named(mut self, name: impl Into<String>) -> Task {
        self.name = Some(name.into());
        self
    }

    /// A section of the worker's brief after the task, unseen by the critic.
    pub fn section(mut self, text: impl Into<String>) -> Task {
        self.sections.push(text.into());
        self
    }

    /// One more check, after the ones set.
    pub fn check(mut self, evaluator: Evaluator) -> Task {
        self.checks.push(evaluator);
        self
    }

    /// The critic.
    pub fn critic(mut self, evaluator: Evaluator) -> Task {
        self.critic = Some(evaluator);
        self
    }

    /// What the critic gets below its rubric besides the worker's task.
    pub fn critic_context(mut self, text: impl Into<String>) -> Task {
        self.critic_context = text.into();
        self
    }

    /// Repair rounds after the first session.
    pub fn repairs(mut self, n: usize) -> Task {
        self.repairs = n;
        self
    }

    /// The script that does what it can before the worker.
    pub fn first(mut self, script: Evaluator) -> Task {
        self.first = Some(script);
        self
    }

    /// What the step reads.
    pub fn inputs<I: IntoIterator<Item = S>, S: Into<String>>(mut self, paths: I) -> Task {
        self.inputs = Some(paths.into_iter().map(Into::into).collect());
        self
    }

    /// What the step writes.
    pub fn outputs<I: IntoIterator<Item = S>, S: Into<String>>(mut self, paths: I) -> Task {
        self.outputs = Some(paths.into_iter().map(Into::into).collect());
        self
    }

    /// What a refresh holds the step to: what it reads and writes.
    pub fn read_set(&self) -> super::ReadSet<'_> {
        super::ReadSet { reads: self.inputs.as_deref(), writes: self.outputs.as_deref() }
    }


    /// An unmet end returns to the caller (who climbs to a next attempt) instead of failing into the repair.
    pub fn climbs(mut self) -> Task {
        self.climbs = true;
        self
    }

    /// Agents that discuss the task before the worker carries it out, until none changes its position.
    pub fn voices<I: IntoIterator<Item = Role>>(mut self, roles: I) -> Task {
        self.voices = roles.into_iter().collect();
        self
    }

    /// The step's name in the flow.
    pub fn name(&self) -> String {
        self.name.clone().or_else(|| self.step.name.clone()).unwrap_or_default()
    }
}

/// What an agent step came to, when it didn't fail (a failed step goes to the repair or ends the run).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// the run didn't reach the step (`--from` is later).
    NotReached,
    /// its evaluators are met and its work kept.
    Done,
    /// after a re-entry, nothing it reads or writes changed since its result and its checks are met: no session ran.
    Refreshed,
    /// it ran again over its result (what it reads changed, or a decision at its re-entry) and changed nothing.
    Unchanged,
    /// the checks are met, the critic still sees this point after its repair round; the work is kept, and
    /// the point is for the humans at the next approval.
    Accepted(String),
    /// a task that [`Task::climbs`] ended unmet, its work kept: why, for the caller's next attempt.
    Unmet(String),
}
