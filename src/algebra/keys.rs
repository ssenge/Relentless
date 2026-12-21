//! The builder methods of a [`Workflow`]: one per key of the workflow file, named as the key (`.writes`, `.max`,
//! `.until`, …). A key that doesn't go with the workflow it is set on panics with the message the file's parser gives
//! ("`writes` doesn't go with `seq`"). [`KEYS`], [`HEADS`], [`ARGS`] and [`RUST_ONLY`] list the names in ONE place, so
//! `tests/symmetry.rs` holds Rust and the workflow file's schema to the same words.

use crate::isolation::Isolation;
use crate::retry::{Dur, RetrySetting};
use crate::workflow::runner::format::{Check, Dispute, FindingsIds, Parallel, Review, Section, Worker};
use crate::workflow::runner::settings::{Critic, Role};
use crate::workflow::term::{Condition, Invariant, Slots, Workflow};

/// The head keys: each one a constructor of the same name (`task(..)`, `seq(..)`, …).
pub const HEADS: &[&str] = &["task", "script", "gate", "condition", "exam", "skip", "block", "seq", "when", "choice", "par", "each",
                             "attempt", "import"];

/// The keys given as a constructor's argument, not a builder method: a task's prompt (`task("prompts/fix.md")`, a file;
/// `task("Fix it.")`, the text), a script's command, a gate's question, an exam's examinee and grader, the
/// body of `when`/`each` (`do`, a Rust keyword).
pub const ARGS: &[&str] = &["prompt", "run", "question", "examinee", "grader", "do"];

/// The calls Rust has and a workflow file has not: `choose` and `input` return a value in direct style, which a file has
/// nowhere to put; `into` makes a direct-style Rust function an atom of a term, and a file has no function to name.
pub const RUST_ONLY: &[&str] = &["choose", "input", "into"];

/// One string or several, as a key that takes a list does: `.writes("add.py")`, `.writes(["a.py", "b.py"])`.
pub trait Strings {
    fn strings(self) -> Vec<String>;
}

impl Strings for &str {
    fn strings(self) -> Vec<String> {
        vec![self.to_string()]
    }
}

impl Strings for String {
    fn strings(self) -> Vec<String> {
        vec![self]
    }
}

impl<S: Into<String>, const N: usize> Strings for [S; N] {
    fn strings(self) -> Vec<String> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<S: Into<String>> Strings for Vec<S> {
    fn strings(self) -> Vec<String> {
        self.into_iter().map(Into::into).collect()
    }
}

/// The head of `w` as the file spells it.
pub(crate) fn head(w: &Workflow) -> &'static str {
    match w {
        Workflow::Ref(_) => "a named atom",
        Workflow::Task(_) => "task",
        Workflow::Script(_) => "script",
        Workflow::Gate(_) => "gate",
        Workflow::Condition(_) => "condition",
        Workflow::Exam(_) => "exam",
        Workflow::Skip(_) => "skip",
        Workflow::Block(_) => "block",
        Workflow::Direct(_) => "a Rust function",
        Workflow::Seq { .. } => "seq",
        Workflow::Until { .. } => "until",
        Workflow::When { .. } => "when",
        Workflow::Choice { .. } => "choice",
        Workflow::Par { .. } => "par",
        Workflow::Each { .. } => "each",
        Workflow::Attempt { .. } => "attempt",
        Workflow::Import(_) => "import",
    }
}

/// A key set on a workflow it doesn't go with: a mistake in the program, said as the file's parser says it.
fn doesnt_go(key: &str, w: &Workflow) -> ! {
    panic!("`{key}` doesn't go with `{}`", head(w))
}

/// A list key, extended.
fn extend(list: &mut Option<Vec<String>>, more: impl Strings) {
    list.get_or_insert_with(Vec::new).extend(more.strings());
}

/// The builder methods of the atoms' own keys: `name(arg: type) [the atoms it goes with] |atom| how it is set;`. The
/// names are collected into `ATOM_KEYS`.
macro_rules! atom_keys {
    ($( $(#[$doc:meta])* $key:ident ($arg:ident : $ty:ty) [$($v:ident),+] |$a:ident| $set:expr; )*) => {
        impl Workflow {
            $(
                $(#[$doc])*
                pub fn $key(mut self, $arg: $ty) -> Workflow {
                    match &mut self {
                        $( Workflow::$v($a) => $set, )+
                        other => doesnt_go(stringify!($key), other),
                    }
                    self
                }
            )*
        }

        /// The atoms' own keys, each a builder method.
        const ATOM_KEYS: &[&str] = &[$(stringify!($key)),*];
    };
}

atom_keys! {
    /// A condition that must hold before it runs (the condition language); one that does not ends the run.
    precondition(c: impl Into<Condition>) [Task, Script, Gate, Condition, Exam] |a| a.precondition.push(c.into());
    /// A check that must hold after it: an evaluator's name, else a command met on exit 0.
    postcondition(check: &str) [Task, Script, Gate, Condition, Exam] |a| a.postcondition.push(Check::Command(check.into()));
    /// What it must keep: conditions that stay met, ratchets, protected paths.
    invariant(inv: Invariant) [Task, Script, Gate, Condition, Exam] |a| a.invariant = Some(inv);
    /// What it writes (globs): its write check fails it when it changes anything else.
    writes(globs: impl Strings) [Task, Script, Gate, Condition, Exam] |a| extend(&mut a.writes, globs);
    /// The role it runs as (a name under `roles:`; default `worker`).
    role(name: &str) [Task] |a| a.role = Some(name.into());
    /// Its worker's agent, model and effort.
    worker(role: Role) [Task, Exam] |a| a.worker = Some(role);
    /// Its critic: `Critic::On(false)`, `Critic::On(true)` or a role.
    critic(critic: Critic) [Task, Exam] |a| a.critic = Some(critic);
    /// The role's framing: a file in the workflow's folder (one word ending in `.md`), else the text itself.
    role_prompt(prompt: &str) [Task] |a| a.role_prompt = Some(prompt.into());
    /// The critic's rubric: `Review::On(true)` for the conventional file, or its path.
    review(review: Review) [Task] |a| a.review = Some(review);
    /// One more section of its brief.
    sections(section: Section) [Task] |a| a.sections.push(section);
    /// What it may change, in words.
    constraints(text: &str) [Task, Script, Exam] |a| a.constraints = Some(text.into());
    /// What a human tells it on every run.
    note(text: &str) [Task] |a| a.note = Some(text.into());
    /// Its worker's tools, by its agent's names.
    tools(names: impl Strings) [Task] |a| extend(&mut a.tools, names);
    /// A command that does the work by libraries before the agent.
    first(command: &str) [Task] |a| a.first = Some(command.into());
    /// How a session that failed for no fault of the work is tried again.
    retry(retry: RetrySetting) [Task, Exam] |a| a.retry = Some(retry);
    /// The longest one try may run.
    timeout(d: std::time::Duration) [Task, Exam] |a| a.timeout = Some(Dur(d.as_secs()));
    /// Extra arguments of the agent CLI.
    worker_args(args: impl Strings) [Task] |a| extend(&mut a.worker_args, args);
    /// The forward state file.
    state(path: &str) [Task] |a| a.state = Some(path.into());
    /// Its work stages: nothing is evaluated or merged after it.
    stage_only(on: bool) [Task] |a| a.stage_only = on;
    /// `Isolation::None`, `Sandbox` or `Container`.
    isolation(tier: Isolation) [Task] |a| a.isolation = Some(tier);
    /// The image of `Isolation::Container`.
    image(image: &str) [Task] |a| a.image = Some(image.into());
    /// Paths it may read but not write.
    readonly(paths: impl Strings) [Task] |a| a.readonly.extend(paths.strings());
    /// Paths taken back out of `readonly`.
    writable(paths: impl Strings) [Task] |a| a.writable.extend(paths.strings());
    /// Named write-deny lists or globs it may not change.
    deny(globs: impl Strings) [Task, Script, Gate, Exam] |a| a.deny.extend(globs.strings());
    /// Held to the code-quality floor.
    quality(on: bool) [Task] |a| a.quality = on;
    /// A command run when it fails.
    on_fail(command: &str) [Task] |a| a.on_fail = Some(command.into());
    /// The document the human reads before answering.
    doc(path: &str) [Gate] |a| a.doc = Some(path.into());
    /// A command that writes the document.
    prepare(command: &str) [Gate] |a| a.prepare = Some(command.into());
    /// The atom whose work a "no" sends back.
    owner(atom: &str) [Gate] |a| a.owner = Some(atom.into());
    /// The run's work goes live at a "yes".
    go_live(on: bool) [Gate] |a| a.go_live = on;
    /// Where the examinee writes its answers.
    answers(path: &str) [Exam] |a| a.answers = Some(path.into());
    /// The worker that repairs what the grader found.
    repairer(worker: Worker) [Exam] |a| a.repairer = Some(worker);
    /// How many rounds of answers and grading.
    rounds(n: usize) [Exam] |a| a.rounds = Some(n);
    /// Files the examinee starts without.
    fresh(paths: impl Strings) [Exam] |a| a.fresh.extend(paths.strings());
    /// How an exam's rounds are told apart.
    findings_ids(ids: FindingsIds) [Exam] |a| a.findings_ids = Some(ids);
    /// The atom a dispute of the repairer's sends the run back to.
    dispute(dispute: Dispute) [Exam] |a| a.dispute = Some(dispute);
}

/// The keys of atoms and combinators alike, and the companions of the combinators: builder methods written out.
const SHARED_KEYS: &[&str] = &["id", "name", "reads", "before", "after", "meta", "max", "until", "otherwise", "keep_if", "lanes", "with", "slots"];

/// Every key a workflow takes as a builder method.
pub const KEYS: [&[&str]; 2] = [ATOM_KEYS, SHARED_KEYS];

impl Workflow {
    /// Its id: what records, `--from` and a gate's `owner` name it by (default: its prompt's or script's file stem).
    pub fn id(mut self, id: &str) -> Workflow {
        *self.slot("id", |w| match w {
            Workflow::Task(a) => Some(&mut a.id),
            Workflow::Script(a) => Some(&mut a.id),
            Workflow::Gate(a) => Some(&mut a.id),
            Workflow::Condition(a) => Some(&mut a.id),
            Workflow::Exam(a) => Some(&mut a.id),
            Workflow::Skip(a) => Some(&mut a.id),
            Workflow::Seq { head, .. } => Some(&mut head.id),
            Workflow::Par { id, .. } | Workflow::Each { id, .. } => Some(id),
            _ => None,
        }) = Some(id.into());
        self
    }

    /// What the views call it.
    pub fn name(mut self, name: &str) -> Workflow {
        *self.slot("name", |w| match w {
            Workflow::Task(a) => Some(&mut a.name),
            Workflow::Script(a) => Some(&mut a.name),
            Workflow::Gate(a) => Some(&mut a.name),
            Workflow::Condition(a) => Some(&mut a.name),
            Workflow::Exam(a) => Some(&mut a.name),
            Workflow::Skip(a) => Some(&mut a.name),
            Workflow::Seq { head, .. } => Some(&mut head.name),
            Workflow::Par { name, .. } | Workflow::Each { name, .. } => Some(name),
            _ => None,
        }) = Some(name.into());
        self
    }

    /// What it reads (globs; none: everything). On the outermost workflow, what the workflow reads from outside it.
    pub fn reads(mut self, globs: impl Strings) -> Workflow {
        extend(self.slot("reads", |w| match w {
            Workflow::Task(a) => Some(&mut a.reads),
            Workflow::Script(a) => Some(&mut a.reads),
            Workflow::Gate(a) => Some(&mut a.reads),
            Workflow::Condition(a) => Some(&mut a.reads),
            Workflow::Exam(a) => Some(&mut a.reads),
            Workflow::Seq { head, .. } => Some(&mut head.reads),
            _ => None,
        }), globs);
        self
    }

    /// Commands run before it; one that fails makes it unmet.
    pub fn before(mut self, commands: impl Strings) -> Workflow {
        self.commands("before").0.extend(commands.strings());
        self
    }

    /// Commands run after it; one that fails makes it unmet.
    pub fn after(mut self, commands: impl Strings) -> Workflow {
        self.commands("after").1.extend(commands.strings());
        self
    }

    /// What the views show of it.
    pub fn meta(mut self, meta: serde_yaml::Value) -> Workflow {
        *self.slot("meta", |w| match w {
            Workflow::Task(a) => Some(&mut a.meta),
            Workflow::Script(a) => Some(&mut a.meta),
            Workflow::Gate(a) => Some(&mut a.meta),
            Workflow::Condition(a) => Some(&mut a.meta),
            Workflow::Exam(a) => Some(&mut a.meta),
            Workflow::Skip(a) => Some(&mut a.meta),
            Workflow::Seq { head, .. } => Some(&mut head.meta),
            _ => None,
        }) = Some(meta);
        self
    }

    /// The most times it runs: an `until`'s repeats, else a task's or an exam's rounds.
    pub fn max(mut self, n: usize) -> Workflow {
        match &mut self {
            Workflow::Task(a) => a.max = Some(n),
            Workflow::Exam(a) => a.max = Some(n),
            Workflow::Until { max, .. } => *max = Some(n as u32),
            other => doesnt_go("max", other),
        }
        self
    }

    /// This workflow again until `condition` holds (`tests & readability.at_least(80)`), bounded with `.max(n)`: any
    /// workflow, as the file's `until:` on any node.
    pub fn until(self, condition: impl Into<Condition>) -> Workflow {
        Workflow::Until { condition: condition.into(), body: Box::new(self), max: None }
    }

    /// What a `when` runs when its condition does not hold.
    pub fn otherwise(mut self, w: Workflow) -> Workflow {
        match &mut self {
            Workflow::When { otherwise, .. } => *otherwise = Some(Box::new(w)),
            other => doesnt_go("otherwise", other),
        }
        self
    }

    /// The condition an `attempt` is kept on (instead of its being met).
    pub fn keep_if(mut self, condition: impl Into<Condition>) -> Workflow {
        match &mut self {
            Workflow::Attempt { keep_if, .. } => *keep_if = Some(condition.into()),
            other => doesnt_go("keep_if", other),
        }
        self
    }

    /// How a `par`'s or `each`'s items run as lanes.
    pub fn lanes(mut self, lanes: Parallel) -> Workflow {
        match &mut self {
            Workflow::Par { lanes: l, .. } | Workflow::Each { lanes: l, .. } => *l = Some(lanes),
            other => doesnt_go("lanes", other),
        }
        self
    }

    /// A variable an `import` binds for the imported workflow.
    pub fn with(mut self, name: &str, value: &str) -> Workflow {
        match &mut self {
            Workflow::Import(i) => drop(i.with.insert(name.into(), value.into())),
            other => doesnt_go("with", other),
        }
        self
    }

    /// An `import`'s slots: the export's parameters, filled here.
    pub fn slots(mut self, slots: Slots) -> Workflow {
        match &mut self {
            Workflow::Import(i) => i.slots = slots,
            other => doesnt_go("slots", other),
        }
        self
    }

    /// The `key` field `pick` finds in this workflow, or the panic that it doesn't go with it.
    fn slot<T>(&mut self, key: &str, pick: impl FnOnce(&mut Workflow) -> Option<&mut T>) -> &mut T {
        let h = head(self);
        match pick(self) {
            Some(t) => t,
            None => panic!("`{key}` doesn't go with `{h}`"),
        }
    }

    /// The `before` and `after` command lists of an atom or a `seq` (`key` names the one asked for).
    fn commands(&mut self, key: &str) -> (&mut Vec<String>, &mut Vec<String>) {
        match self {
            Workflow::Task(a) => (&mut a.before, &mut a.after),
            Workflow::Script(a) => (&mut a.before, &mut a.after),
            Workflow::Gate(a) => (&mut a.before, &mut a.after),
            Workflow::Condition(a) => (&mut a.before, &mut a.after),
            Workflow::Exam(a) => (&mut a.before, &mut a.after),
            Workflow::Seq { head, .. } => (&mut head.before, &mut head.after),
            other => doesnt_go(key, other),
        }
    }
}

impl Role {
    /// A role on `agent` (`claude`, `codex`, `copilot`, or one under `agents:`), its model and effort the agent's own.
    pub fn agent(agent: &str) -> Role {
        Role { agent: Some(agent.into()), ..Role::default() }
    }

    /// This role with `model`.
    pub fn model(mut self, model: &str) -> Role {
        self.model = Some(model.into());
        self
    }

    /// This role with `effort` (`low` … `max`).
    pub fn effort(mut self, effort: &str) -> Role {
        self.effort = Some(effort.into());
        self
    }
}

impl Slots {
    /// These slots with `check` added to the export's postcondition.
    pub fn postcondition(mut self, check: &str) -> Slots {
        self.postcondition.push(Check::Command(check.into()));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    /// A key sets its field; a list key adds; `.until` wraps, and `.max` then bounds the `until`.
    #[test]
    fn keys_set_what_the_file_would_say() {
        let tests = crate::core::model::Evaluator::native("tests", |_| crate::core::model::Evaluation::binary(true));
        let w = task("prompts/fix.md").writes("add.py").writes(["b.py"]).until(tests).max(3);
        let Workflow::Until { condition, body, max } = w else { panic!("an until") };
        assert_eq!((condition.as_str(), max), ("tests", Some(3)));
        let Workflow::Task(a) = *body else { panic!("a task") };
        assert_eq!(a.writes.unwrap(), ["add.py", "b.py"]);
    }

    /// A key on a workflow it doesn't go with is refused with the parser's words.
    #[test]
    #[should_panic(expected = "`writes` doesn't go with `seq`")]
    fn a_key_that_doesnt_go_panics() {
        let _ = seq([]).writes("x");
    }
}
