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
    /// Make this run the one this thread's workflows run on (`task(..).run()`, `evaluator(..).met()`), until the
    /// [`Current`] it returns is dropped.
    pub fn enter(self) -> Current {
        let run = Arc::new(self);
        CURRENT.with(|c| c.borrow_mut().push(run.clone()));
        Current(run)
    }
}

/// `f` on this thread's run if there is one already (made current, or opened by default); none is opened for it.
pub(crate) fn existing<T>(f: impl FnOnce(&Relentless) -> T) -> Option<T> {
    let run = CURRENT.with(|c| c.borrow().last().cloned()).or_else(|| OPENED.with(|o| o.borrow().clone()))?;
    Some(f(&run))
}

/// The evaluator `name` as a run in the current directory would resolve it from its files ([`main`]'s workflow folder,
/// else the project's `rlt/`), with no run opened: a workflow built before it runs names its evaluators so.
pub(crate) fn unopened_evaluator(name: &str) -> Result<crate::core::model::Evaluator, Fatal> {
    let project = std::path::Path::new(".");
    let folder = FOLDER.with(|f| f.borrow().clone()).filter(|f| f.is_dir()).unwrap_or_else(|| crate::paths::config_base(project));
    super::facade::file_evaluator(name, &folder, project)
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
    /// The folder of the Rust workflow [`main`] runs: the folder of its name beside it ([`crate::paths::workflow_folder`]).
    static FOLDER: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
}

/// What a program's `main` returns under `#[relentless::main]`: how it ended ([`crate::algebra::Outcome`], direct
/// style), or the workflow rlt runs ([`crate::algebra::Workflow`]).
pub trait Ending {
    /// How it ended: the outcome itself, or the workflow run.
    fn ending(self) -> crate::algebra::Outcome;
}

impl Ending for crate::algebra::Outcome {
    fn ending(self) -> crate::algebra::Outcome {
        self
    }
}

impl Ending for crate::algebra::Workflow {
    fn ending(self) -> crate::algebra::Outcome {
        self.run()
    }
}

/// The body of `#[relentless::main]`: runs the program's `main` (`source` is its file), and the workflow it returns, and
/// turns how it ended into the run's ending and the process's exit code: met 0, not met or blocked 3, a ceiling or a
/// stop the run's own code, an error 1.
#[doc(hidden)]
pub fn main<E: Ending>(source: &str, body: fn() -> E) -> std::process::ExitCode {
    FOLDER.with(|f| *f.borrow_mut() = crate::paths::workflow_folder(std::path::Path::new(source)));
    let outcome = body().ending();
    let run = OPENED.with(|o| o.borrow_mut().take());
    CURRENT.with(|c| c.borrow_mut().clear());
    if let (Err(Fatal::Unmet(why) | Fatal::Blocked(why)), Some(run)) = (&outcome, &run) {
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
        Fatal::Unmet(_) | Fatal::Blocked(_) => eprintln!("{e}"),
        _ => {
            eprintln!("error: {e}");
            if let Err(w) = crate::report::amend_to_error(&format!("{e}")) {
                eprintln!("error: cannot correct the run report: {w}");
            }
        }
    }
    std::process::ExitCode::from(e.exit_code())
}
