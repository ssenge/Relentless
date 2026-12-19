//! The algebra in Rust: functions that build a [`Workflow`] term, run by [`Relentless::run_workflow`]. An option beside the
//! direct style (`rlt.run(&a)?; if … { rlt.run(&b)?; }`), never a requirement: a term is a value, so it can be built once,
//! passed around, printed and run on a fork.
//!
//! ```ignore
//! use relentless::prelude::*;
//! let w = until("tests", 4, agent(fix, Contract::default())) >> (agent(a, Contract::default().post("tests")) | agent(b, Contract::default()));
//! rlt.run_workflow(&w)?;
//! ```
//!
//! `>>` is `seq`, `|` is `choice`. Conditions are the condition language over evaluator names (`tests AND lint`,
//! `coverage.value >= 80`): the evaluators given with [`Relentless::evaluators`], else the files of `rlt/evaluators/`.

use std::ops::{BitOr, Shr};

use crate::driver::{Atom, Fatal, Relentless};
use crate::workflow::process::format::Items;
use crate::workflow::term::atoms::{ConditionAtom, GateAtom, ScriptAtom, SkipAtom};
use crate::workflow::term::node::SeqHead;
pub use crate::workflow::modules::Module;
pub use crate::workflow::term::{Condition, Conditions, Contract, Func, Import, Invariant, Workflow};

/// The items in order: the first that is not met ends it.
pub fn seq(items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Seq { head: SeqHead::default(), items: items.into_iter().collect() }
}

/// `body` again while `condition` does not hold, at most `max` times.
pub fn until(condition: &str, max: u32, body: Workflow) -> Workflow {
    Workflow::Until { condition: cond(condition), body: Box::new(body), max: Some(max) }
}

/// `body` when `condition` holds; otherwise nothing (which is met).
pub fn when(condition: &str, body: Workflow) -> Workflow {
    Workflow::When { condition: Conditions::One(cond(condition)), body: Box::new(body), otherwise: None }
}

/// `body` when `condition` holds, else `otherwise`.
pub fn when_else(condition: &str, body: Workflow, otherwise: Workflow) -> Workflow {
    Workflow::When { condition: Conditions::One(cond(condition)), body: Box::new(body), otherwise: Some(Box::new(otherwise)) }
}

/// The items tried in order, each an attempt: the first that is met is kept, every try before it rolled back.
pub fn choice(items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Choice { items: items.into_iter().collect(), until: None }
}

/// [`choice`] where a try counts only when it is met and `condition` holds after it.
pub fn choice_until(condition: &str, items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Choice { items: items.into_iter().collect(), until: Some(cond(condition)) }
}

/// The items at once, each in a fork of its own, merged in their order.
pub fn par(items: impl IntoIterator<Item = Workflow>) -> Workflow {
    Workflow::Par { id: None, name: None, lanes: None, items: items.into_iter().collect() }
}

/// `body` once per item of the list in `file` (its `units`, each keyed by `id`), with `{{ item }}` and `{{ item.<field> }}` set.
pub fn each(file: &str, body: Workflow) -> Workflow {
    let items_source = Items { file: file.into(), list: None, items: None, key: None };
    Workflow::Each { id: None, name: None, lanes: None, items_source, body: Box::new(body) }
}

/// `body` as one attempt: kept when it is met, else rolled back.
pub fn attempt(body: Workflow) -> Workflow {
    Workflow::Attempt { body: Box::new(body), keep_if: None }
}

/// `body` as one attempt: kept when `condition` holds after it, else rolled back.
pub fn attempt_keep_if(condition: &str, body: Workflow) -> Workflow {
    Workflow::Attempt { body: Box::new(body), keep_if: Some(cond(condition)) }
}

/// An agent's work: `rlt.run(&atom)`, then the contract's postcondition (its precondition before).
pub fn agent(atom: Atom, contract: Contract) -> Workflow {
    let name = atom.name.clone().unwrap_or_else(|| "agent".into());
    func(name, contract, move |rlt| rlt.run(&atom).map(|_| true))
}

/// A Rust function as an atom: `body` does its work on the facade and says whether it did; the contract is checked around it.
pub fn func(name: impl Into<String>, contract: Contract, body: impl Fn(&Relentless) -> Result<bool, Fatal> + Send + Sync + 'static) -> Workflow {
    Workflow::Func(Box::new(Func::new(name, body).contract(contract)))
}

/// A command run in the project: met when it exits 0, what it wrote committed.
pub fn script(id: &str, run: &str) -> Workflow {
    Workflow::Script(Box::new(ScriptAtom { id: Some(id.into()), run: Some(run.into()), ..ScriptAtom::default() }))
}

/// A human's yes (met) or no.
pub fn gate(id: &str, question: &str) -> Workflow {
    Workflow::Gate(Box::new(GateAtom { id: Some(id.into()), question: Some(question.into()), ..GateAtom::default() }))
}

/// A condition the world must meet: its contract's postcondition, read now.
pub fn condition(id: &str, contract: Contract) -> Workflow {
    let Contract { precondition, postcondition, invariant, reads, writes } = contract;
    Workflow::Condition(Box::new(ConditionAtom { id: Some(id.into()), precondition, postcondition, invariant, reads, writes, ..ConditionAtom::default() }))
}

/// A place kept in the order and not run (met).
pub fn skip(id: &str) -> Workflow {
    Workflow::Skip(Box::new(SkipAtom { id: Some(id.into()), ..SkipAtom::default() }))
}

/// The atom named `name` (given with [`Relentless::atoms`]).
pub fn named(name: &str) -> Workflow {
    Workflow::Ref(name.into())
}

/// An export of a module given with [`Relentless::modules`]: `import("greet.hello")`, or an [`Import`] with its variables
/// and slots (`import(Import::new("greet.hello").with("who", "world").post("loud"))`).
pub fn import(i: impl Into<Import>) -> Workflow {
    Workflow::Import(Box::new(i.into()))
}

fn cond(text: &str) -> Condition {
    Condition(text.into())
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

/// A `seq` that is not a phase: no id, name, commands or view data.
fn is_plain(h: &SeqHead) -> bool {
    h.id.is_none() && h.name.is_none() && h.pre.is_empty() && h.post.is_empty() && h.meta.is_none()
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

    /// A contract's `post` is a check by name; `pre` a condition.
    #[test]
    fn a_contract_reads_as_written() {
        let c = Contract::default().pre("ready").post("tests");
        assert_eq!((c.precondition[0].as_str(), c.postcondition[0].command()), ("ready", Some("tests")));
    }
}
