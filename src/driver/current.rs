//! The run a workflow runs on, implicit: [`Workflow::run`](crate::algebra::Workflow::run) and the other direct-style calls
//! ask [`with`] for it. It is this thread's [`Relentless`]: the one [`Relentless::enter`] made current (a test, a program
//! with run settings of its own), else the project in the current directory, opened at the first call and ended by
//! [`main`] when the program's `main` returns.

use std::cell::RefCell;
use std::sync::Arc;

use super::{Fatal, Relentless};
use crate::plugin::RunOutcome;

thread_local! {
    /// The runs made current on this thread, the last one in use; the first may be the one opened by default.
    static CURRENT: RefCell<Vec<Arc<Relentless>>> = const { RefCell::new(Vec::new()) };
    /// The run opened by default on this thread, which [`main`] ends.
    static OPENED: RefCell<Option<Arc<Relentless>>> = const { RefCell::new(None) };
}

/// A run made current on this thread by [`Relentless::enter`]; dropping it ends its use here (and the run, once nothing
/// else holds it).
pub struct Current(Arc<Relentless>);

impl std::ops::Deref for Current {
    type Target = Relentless;
    fn deref(&self) -> &Relentless {
        &self.0
    }
}

impl Drop for Current {
    fn drop(&mut self) {
        CURRENT.with(|c| c.borrow_mut().retain(|r| !Arc::ptr_eq(r, &self.0)));
    }
}

impl Relentless {
    /// Make this run the one this thread's workflows run on (`agent(..).run()`, `evaluator(..).met()`), until the
    /// [`Current`] it returns is dropped.
    pub fn enter(self) -> Current {
        let run = Arc::new(self);
        CURRENT.with(|c| c.borrow_mut().push(run.clone()));
        Current(run)
    }
}

/// `f` on this thread's run; with none made current, the project in the current directory is opened for it.
pub(crate) fn with<T>(f: impl FnOnce(&Relentless) -> T) -> Result<T, Fatal> {
    let run = match CURRENT.with(|c| c.borrow().last().cloned()) {
        Some(run) => run,
        None => opened()?,
    };
    Ok(f(&run))
}

/// The run opened by default on this thread: the current directory, the workflow's folder the one [`main`] was given.
fn opened() -> Result<Arc<Relentless>, Fatal> {
    if let Some(run) = OPENED.with(|o| o.borrow().clone()) {
        return Ok(run);
    }
    let mut run = Relentless::open(".")?;
    if let Some(folder) = FOLDER.with(|f| f.borrow().clone()).filter(|f| f.is_dir()) {
        run = run.folder(folder);
    }
    let run = Arc::new(run);
    OPENED.with(|o| *o.borrow_mut() = Some(run.clone()));
    CURRENT.with(|c| c.borrow_mut().insert(0, run.clone()));
    Ok(run)
}

thread_local! {
    /// The folder of the Rust workflow [`main`] runs: its source file's name without `.rs`.
    static FOLDER: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
}

/// The body of `#[relentless::main]`: runs the program's `main` (`source` is its file) and turns how it ended into the
/// run's ending and the process's exit code: met 0, not met 3, a ceiling or a stop the run's own code, an error 1.
#[doc(hidden)]
pub fn main(source: &str, body: fn() -> crate::algebra::Outcome) -> std::process::ExitCode {
    FOLDER.with(|f| *f.borrow_mut() = Some(std::path::Path::new(source).with_extension("")));
    let outcome = body();
    let run = OPENED.with(|o| o.borrow_mut().take());
    CURRENT.with(|c| c.borrow_mut().clear());
    if let (Err(Fatal::Unmet(why)), Some(run)) = (&outcome, &run) {
        run.finish_with(RunOutcome::Halt, why.clone());
    }
    // the run ends here, its report written, before an error corrects it
    drop(run);
    exit(outcome)
}

#[doc(hidden)]
/// The exit code of how a workflow ended, an error reported (and the report corrected to say so).
pub fn exit(outcome: crate::algebra::Outcome) -> std::process::ExitCode {
    let Err(e) = outcome else { return std::process::ExitCode::SUCCESS };
    match &e {
        Fatal::Ended(_) => {}
        Fatal::Unmet(why) => eprintln!("not met: {why}"),
        _ => {
            eprintln!("error: {e}");
            if let Err(w) = crate::report::amend_to_error(&format!("{e}")) {
                eprintln!("error: cannot correct the run report: {w}");
            }
        }
    }
    std::process::ExitCode::from(e.exit_code())
}
