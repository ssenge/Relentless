//! The README's graph workflow: control flow no workflow file can say. Three tries run at once, each in a worktree of its own; the
//! first that meets a quick evaluator and then a slow one is merged (`&&` never runs the slow evaluator on a try the quick one
//! rejected); when none passes, a human is asked. It is a Rust program: any `if`, `for`, `match` or library works the same way.
//!
//! Run it in a git repository that holds `add.py` and `rlt/evaluators/{tests,no_literal}.sh` (the demo project of
//! `examples/hello`, its evaluators moved to `rlt/evaluators/`):   cargo run --example graph

use rayon::prelude::*;
use relentless::prelude::*;

fn main() -> std::process::ExitCode {
    relentless::driver::run(|| {
        let mut rlt = Relentless::open(".")?;
        let quick = Evaluator::script("tests", "rlt/evaluators/tests.sh");
        let slow = Evaluator::script("no-literal", "rlt/evaluators/no_literal.sh");   // in a real project: the full suite
        let fix = Atom::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3 by adding the numbers. Change only add.py.");

        // fan out: three tries at once, each in a worktree of its own
        let tries = [rlt.fork()?, rlt.fork()?, rlt.fork()?];
        tries.par_iter().for_each(|t| {
            let _ = t.step(&fix).and_then(|_| t.attempt());
        });

        // fan in: keep the first try that passes, drop (discard) the others
        match tries.into_iter().find(|t| t.evaluator(&quick).met() && t.evaluator(&slow).met()) {
            Some(best) => {
                rlt.merge(best)?;
            }
            None => rlt.block("none of three tries passed: a human is needed")?,
        }
        Ok(())
    })
}
