//! The algebra in Rust: ONE type, [`Workflow`], for an atom and for a term of atoms. Constructors make the atoms (`agent`,
//! `script`, `gate`, `condition`, `exam`, `skip`, `import`) and the combinators (`seq`, `choice`, `until`, `when`, `par`,
//! `each`, `attempt`); builder methods named as the workflow file's keys set the rest (`.writes("add.py")`,
//! `.until("tests")`, `.max(3)`, [`keys`]); `>>` is `seq` and `|` is `choice`. [`Workflow::run`] runs any of them.
//!
//! ```ignore
//! use relentless::prelude::*;
//!
//! #[relentless::main]
//! fn main() -> Outcome {
//!     agent("prompts/fix.md").writes("add.py").until("tests AND readability >= 80").max(3).run()?;
//!     gate("Approve the change to add.py?").run()
//! }
//! ```
//!
//! Conditions are the condition language over evaluator names (`tests AND lint`, `coverage >= 80`): a name is its
//! evaluator's file in the workflow's folder (`evaluators/<name>.sh` or `.md`), else in the project's `rlt/evaluators/`.

mod keys;

use std::ops::{BitOr, Shr};

pub use keys::{Strings, ARGS, HEADS, KEYS, RUST_ONLY};
pub(crate) use keys::head;

use crate::core::model::{Evaluation, Evaluator};
use crate::driver::{current, Fatal};
use crate::workflow::runner::format::{Check, Items, Worker};
use crate::workflow::term::atoms::{AgentAtom, ConditionAtom, ExamAtom, GateAtom, ScriptAtom, SkipAtom};
use crate::workflow::term::node::SeqHead;
pub use crate::workflow::modules::Module;
pub use crate::workflow::runner::settings::Role;
pub use crate::workflow::term::{Condition, Import, Invariant, Slots, Workflow};

/// How a workflow ended: `Ok` when it was met, else why not ([`Fatal`]: not met, blocked, a ceiling, `rlt stop`, an
/// error). `?` passes the ending on; [`crate::main`] turns it into the run's exit code.
pub type Outcome<T = ()> = Result<T, Fatal>;

/// An agent's work: a fresh session of the default agent on `prompt`, the workflow file's `prompt`: one word ending in
/// `.md` is a FILE in the workflow's folder, anything else the prompt's text. Named after the file's stem unless `.id(..)`
/// says otherwise.
pub fn agent(prompt: &str) -> Workflow {
    Workflow::Agent(Box::new(AgentAtom { prompt: Some(prompt.into()), ..AgentAtom::default() }))
}

/// A command run in the project (`run`): met when it exits 0, what it wrote committed. Named after its first word's stem.
pub fn script(run: &str) -> Workflow {
    Workflow::Script(Box::new(ScriptAtom { run: Some(run.into()), ..ScriptAtom::default() }))
}

/// A human's decision: met on "yes". [`Workflow::choose`] and [`Workflow::input`] ask for other answers.
pub fn gate(question: &str) -> Workflow {
    Workflow::Gate(Box::new(GateAtom { question: Some(question.into()), ..GateAtom::default() }))
}

/// A condition a human makes true outside the run: met when its `check` (an evaluator's name, else a command) holds now.
pub fn condition(check: &str) -> Workflow {
    Workflow::Condition(Box::new(ConditionAtom { postcondition: vec![Check::Command(check.into())], ..ConditionAtom::default() }))
}

/// An exam: the `examinee` (a prompt file) answers about the work, the `grader` (a rubric) grades it.
pub fn exam(examinee: &str, grader: &str) -> Workflow {
    let examinee = Worker { prompt: examinee.into(), sections: vec![], deny: vec![] };
    Workflow::Exam(Box::new(ExamAtom { examinee: Some(examinee), grader: Some(grader.into()), ..ExamAtom::default() }))
}

/// A place kept in the order and not run (met).
pub fn skip(id: &str) -> Workflow {
    Workflow::Skip(Box::new(SkipAtom { id: Some(id.into()), ..SkipAtom::default() }))
}

/// An export of a module: `import("greet.hello")` (`<module>.<export>`), its module a folder beside the workflow.
pub fn import(name: &str) -> Workflow {
    Workflow::Import(Box::new(Import::new(name)))
}

/// The items in order: the first that is not met ends it.
pub fn seq(items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Seq { head: SeqHead::default(), items: items.into_iter().collect() }
}

/// The items tried in order, each an attempt: the first that is met is kept, every try before it rolled back.
pub fn choice(items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Choice { items: items.into_iter().collect(), until: None }
}

/// The items at once, each in a fork of its own, merged in their order.
pub fn par(items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Par { id: None, name: None, lanes: None, items: items.into_iter().collect() }
}

/// `body` again while `condition` does not hold (bounded with `.max(n)`).
pub fn until(condition: &str, body: Workflow) -> Workflow {
    Workflow::Until { condition: Condition(condition.into()), body: Box::new(body), max: None }
}

/// `body` when `condition` holds; otherwise `.otherwise(..)`, or nothing (which is met).
pub fn when(condition: &str, body: Workflow) -> Workflow {
    Workflow::When { condition: crate::workflow::term::Conditions::One(Condition(condition.into())), body: Box::new(body), otherwise: None }
}

/// `body` once per item of the list in `file` (its `units`, each keyed by `id`), with `{{ item }}` and `{{ item.<field> }}` set.
pub fn each(file: &str, body: Workflow) -> Workflow {
    let items_source = Items { file: file.into(), list: None, items: None, key: None };
    Workflow::Each { id: None, name: None, lanes: None, items_source, body: Box::new(body) }
}

/// `body` as ONE attempt: kept when it is met (or its `.keep_if(..)` holds), else rolled back. An atom alone is an attempt
/// already; this makes one of several.
pub fn attempt(body: Workflow) -> Workflow {
    Workflow::Attempt { body: Box::new(body), keep_if: None }
}

/// The evaluator `name`: its file in the workflow's folder (`evaluators/<name>.sh` or `.md`), else in the project's
/// `rlt/evaluators/`, else one the run declares. Ask it with [`Evaluator::met`] or [`Evaluator::value`].
pub fn evaluator(name: &str) -> Evaluator {
    match current::with(|rlt| rlt.named_evaluator(name)) {
        Ok(Ok(e)) => e,
        // asked, it can't tell why: the name resolves to nothing, or there is no run
        Ok(Err(e)) | Err(e) => {
            let why = e.to_string();
            Evaluator::native(name, move |_| Evaluation::failed(why.clone()))
        }
    }
}

/// Stop for a human: say `reason` and wait until the operator answers `rlt send resume` (`Ok`) or ends the run.
pub fn block(reason: &str) -> Outcome {
    current::with(|rlt| rlt.block(reason))?
}

impl Workflow {
    /// Run this workflow on the run's project: `Ok` when it is met. Every atom is an attempt of its own: its work is kept
    /// when it is met and nothing regressed, else rolled back.
    pub fn run(&self) -> Outcome {
        let met = current::with(|rlt| rlt.run_term(self))??;
        if met { Ok(()) } else { Err(Fatal::Unmet(format!("`{}` was not met", self.label()))) }
    }

    /// The static check of this workflow before it runs (`rlt check`): what it `reads` from outside traced to what is
    /// there, its conditions' names resolved. Nothing runs.
    pub fn check(&self) -> Outcome<Vec<crate::check::term::Finding>> {
        current::with(|rlt| rlt.check(self))
    }

    /// A gate asking its question with `options`: the index of the option the human chose.
    pub fn choose<S: AsRef<str>>(&self, options: &[S]) -> Outcome<usize> {
        let options: Vec<&str> = options.iter().map(AsRef::as_ref).collect();
        current::with(|run| run.gate_choose(&self.question("choose"), &options))?
    }

    /// A gate asking its question for a line of text: the human's answer.
    pub fn input(&self) -> Outcome<String> {
        current::with(|run| run.gate_input(&self.question("input")))?
    }

    /// The question of a gate; `what` names the call that needs one.
    fn question(&self, what: &str) -> String {
        match self {
            Workflow::Gate(g) => g.question.clone().unwrap_or_else(|| "go on?".into()),
            other => panic!("`{what}` asks a gate, not `{}`", head(other)),
        }
    }

    /// What a message calls this workflow: an atom's name, else its head.
    pub fn label(&self) -> String {
        crate::driver::atom_name(self).unwrap_or_else(|| head(self).to_string())
    }
}

impl Evaluator {
    /// Whether this evaluator is met now (asked on the run's project); `Err` when it can't tell.
    pub fn met(&self) -> Outcome<bool> {
        self.ask().map(|e| e.met)
    }

    /// The value this evaluator gives now; `Err` when it can't tell or gives none.
    pub fn value(&self) -> Outcome<f64> {
        let e = self.ask()?;
        e.value.ok_or_else(|| Fatal::from_message(format!("`{}` gives no value: {}", self.name, e.rationale())))
    }

    /// This evaluator's evaluation now, or why it can't tell.
    fn ask(&self) -> Outcome<Evaluation> {
        let e = current::with(|rlt| rlt.evaluate(self))?;
        match e.error() {
            Some(why) => Err(Fatal::from_message(format!("`{}` can't tell: {why}", self.name))),
            None => Ok(e),
        }
    }
}

/// `a >> b` is `seq([a, b])`; a chain stays one `seq`.
impl Shr for Workflow {
    type Output = Workflow;
    fn shr(self, rhs: Workflow) -> Workflow {
        match self {
            Workflow::Seq { head, mut items } if is_plain(&head) => {
                items.push(rhs);
                Workflow::Seq { head, items }
            }
            lhs => seq([lhs, rhs]),
        }
    }
}

/// `a | b` is `choice([a, b])`; a chain stays one `choice`.
impl BitOr for Workflow {
    type Output = Workflow;
    fn bitor(self, rhs: Workflow) -> Workflow {
        match self {
            Workflow::Choice { mut items, until: None } => {
                items.push(rhs);
                Workflow::Choice { items, until: None }
            }
            lhs => choice([lhs, rhs]),
        }
    }
}

/// A `seq` that is not a phase: no id, name, commands, reads or view data.
fn is_plain(h: &SeqHead) -> bool {
    h.id.is_none() && h.name.is_none() && h.before.is_empty() && h.after.is_empty() && h.meta.is_none() && h.reads.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `>>` and `|` chain into one `seq` and one `choice`, in order.
    #[test]
    fn the_operators_chain_flat() {
        let w = skip("a") >> skip("b") >> (skip("c") | skip("d") | skip("e"));
        let Workflow::Seq { items, .. } = w else { panic!("a seq") };
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[2], Workflow::Choice { items, until: None } if items.len() == 3));
    }

    /// A prompt is a file when it is one word ending in `.md`, else its text.
    #[test]
    fn a_prompt_is_a_file_when_it_is_one_word_ending_in_md() {
        let split = |v: &str| crate::core::prompts::split(&Some(v.into()));
        assert_eq!(split("prompts/fix.md"), (None, Some("prompts/fix.md".into())));
        assert_eq!(split("Fix it."), (Some("Fix it.".into()), None));
        assert_eq!(split("Update README.md"), (Some("Update README.md".into()), None), "text that ends in .md stays text");
        let Workflow::Agent(a) = agent("prompts/fix.md") else { panic!("an agent") };
        assert_eq!(a.prompt.as_deref(), Some("prompts/fix.md"));
    }
}
