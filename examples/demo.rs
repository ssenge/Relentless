//! A small demo: an agent fixes `add.py` until the tests pass and it reads well, then a human approves; if the fix does
//! not get there, the run stops with a reason. The same workflow four ways, one function each:
//!   1. `as_term`           — a term of the algebra built from functions (`>>` is "then", `|` is "or else"): a value,
//!                            nothing runs until rlt runs it; rlt can check and draw it before
//!   2. `as_term_v2`        — the same term built from `let` values: no parentheses after the names
//!   3. `step_by_step`      — direct style: the same parts, run one after the other (`.run()` = do it now)
//!   4. `with_control_flow` — direct style with plain Rust `for`/`if`
//!
//! `main` runs the term; the two direct-style functions are run by the tests. A direct-style function joins a term
//! through `.into()` (e.g. `fix() >> my_check.into()`).
//! `examples/demo.yaml` is the same workflow as a YAML file. Both find their prompts and evaluators in `examples/demo/`,
//! the folder of their name.

#![allow(clippy::doc_overindented_list_items)] // the descriptions above are aligned in a column

use relentless::prelude::*;

/// The evaluators: `tests` by convention (`demo/evaluators/tests.sh`), `readability` by an explicit path.
fn tests() -> Evaluator { evaluator("tests") }
fn readability() -> Evaluator { evaluator("evaluators/readability.md") }

/// The agent's work, again until the tests pass and the readability is at least 80, at most three rounds.
fn fix() -> Workflow {
    task("prompts/fix.md").until(tests() & readability().at_least(80)).max(3)
}

/// What happens when the fix does not get there.
fn give_up() -> Workflow {
    block("the fix did not reach the bar in three rounds")
}

/// The human's decision.
fn approve() -> Workflow {
    gate("Approve the change to add.py?")
}

/// 1. As a term, from the functions above.
pub fn as_term() -> Workflow {
    (fix() | give_up()) >> approve()
}

/// 2. As a term, from `let` values.
pub fn as_term_v2() -> Workflow {
    let tests = evaluator("tests");
    let readability = evaluator("evaluators/readability.md");
    let fix = task("prompts/fix.md").until(tests & readability.at_least(80)).max(3);
    let give_up = block("the fix did not reach the bar in three rounds");
    let approve = gate("Approve the change to add.py?");
    (fix | give_up) >> approve
}

/// 3. Direct style: each part runs on its own.
pub fn step_by_step() -> Outcome {
    (fix() | give_up()).run()?;
    approve().run()
}

/// 4. Direct style with plain Rust control flow: the same work without `until`, written as a loop.
pub fn with_control_flow() -> Outcome {
    let fix = task("prompts/fix.md");
    for _ in 0..3 {
        if tests().met()? && readability().value()? >= 80.0 {
            return approve().run();
        }
        fix.run()?;
    }
    give_up().run()
}

/// rlt runs the workflow `main` returns.
#[relentless::main]
fn main() -> Workflow {
    as_term()
}
