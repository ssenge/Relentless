//! The graph workflow of `examples/graph.rs` as a TERM of the algebra instead of direct Rust: up to three tries at the
//! fix, each an attempt of its own, the first that meets the quick evaluator and then the slow one kept (a postcondition
//! asks its checks in order, so the slow one never runs on a try the quick one rejected) and the tries before it rolled
//! back; when none passes, a human is asked. `|` is `choice`, `>>` is `seq`. The tries run one after the other here (a
//! `choice` is ordered); `par([...])` would run them at once and merge them all.
//!
//! Run it in a git repository that holds `add.py` and `rlt/evaluators/{tests,no_literal}.sh` (the demo project of
//! `examples/hello`, its evaluators moved to `rlt/evaluators/`):   cargo run --example algebra

use relentless::prelude::*;

#[relentless::main]
fn main() -> Outcome {
    let try_fix = || {
        task("Fix add.py so that `python3 add.py` prints 3 by adding the numbers. Change only add.py.")
            .id("fix").postcondition("tests").postcondition("no_literal")
    };
    match (try_fix() | try_fix() | try_fix()).run() {
        Err(Fatal::Unmet(_)) => block("none of three tries passed: a human is needed").run(),
        done => done,
    }
}
