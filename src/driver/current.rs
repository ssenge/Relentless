//! The run a workflow runs on, implicit: [`Workflow::run`](crate::algebra::Workflow::run) and the other direct-style calls
//! ask [`with`] for it. It is this thread's [`Relentless`]: the one [`Relentless::enter`] made current (a test, a program
//! with run settings of its own), else the project in the current directory, opened at the first call and ended by
//! [`main`] when the program's `main` returns. A term runs on the run's executor ([`with_exec`]): made with the run the
//! first time one is asked for, or the one a workflow file's run (or a lane of it) made current ([`enter_exec`]).

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use super::{Fatal, Relentless};
use crate::exec::context::Exec;
use crate::plugin::RunOutcome;

/// A run made current on this thread, with the executor its terms run on (made at the first term).
struct Entry {
    run: Arc<Relentless>,
    exec: OnceCell<Rc<Exec>>,
}

impl Entry {
    fn of(run: Arc<Relentless>) -> Entry {
        Entry { run, exec: OnceCell::new() }
    }
}

thread_local! {
    /// The runs made current on this thread, the last one in use; the first may be the one opened by default.
    static CURRENT: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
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
        // the executor goes first (it holds the run too), outside the borrow: its end may write the history
        let gone: Vec<Entry> = CURRENT.with(|c| {
            let mut c = c.borrow_mut();
            let (gone, kept) = std::mem::take(&mut *c).into_iter().partition(|e| Arc::ptr_eq(&e.run, &self.0));
            *c = kept;
            gone
        });
        drop(gone);
    }
}

impl Relentless {
    /// Make this run the one this thread's workflows run on (`task(..).run()`, `evaluator(..).met()`), until the
    /// [`Current`] it returns is dropped.
    pub fn enter(self) -> Current {
        let run = Arc::new(self);
        CURRENT.with(|c| c.borrow_mut().push(Entry::of(run.clone())));
        Current(run)
    }
}

/// Make `exec` (a workflow file's run, a lane of it) the one this thread's terms run on, until the [`Current`] it returns
/// is dropped: a Rust function in its term runs its own calls there.
pub fn enter_exec(exec: Rc<Exec>) -> Current {
    let run = exec.relentless();
    let entry = Entry::of(run.clone());
    let _ = entry.exec.set(exec);
    CURRENT.with(|c| c.borrow_mut().push(entry));
    Current(run)
}

/// `f` on the executor of this thread's run (made now if the run has none yet); with no run current, the project in the
/// current directory is opened for it.
pub(crate) fn with_exec<T>(f: impl FnOnce(&Exec) -> T) -> Result<T, Fatal> {
    if CURRENT.with(|c| c.borrow().is_empty()) {
        opened()?;
    }
    let exec = CURRENT.with(|c| {
        let c = c.borrow();
        let top = c.last().expect("a run is current");
        top.exec.get_or_init(|| Rc::new(Exec::for_rust(top.run.clone()))).clone()
    });
    Ok(f(&exec))
}

/// `f` on this thread's run if there is one already (made current, or opened by default); none is opened for it.
pub(crate) fn existing<T>(f: impl FnOnce(&Relentless) -> T) -> Option<T> {
    let run = CURRENT.with(|c| c.borrow().last().map(|e| e.run.clone())).or_else(|| OPENED.with(|o| o.borrow().clone()))?;
    Some(f(&run))
}

/// The evaluator `name` as a run in the current directory would resolve it from its files ([`main`]'s workflow folder,
/// else the project's `rlt/`), with no run opened: a workflow built before it runs names its evaluators so.
pub(crate) fn unopened_evaluator(name: &str) -> Result<crate::core::model::Evaluator, Fatal> {
    let project = std::path::Path::new(".");
    let folder = FOLDER.with(|f| f.borrow().clone()).unwrap_or_else(|| crate::paths::config_base(project));
    super::facade::file_evaluator(name, &folder, project)
}

/// `f` on this thread's run; with none made current, the project in the current directory is opened for it.
pub(crate) fn with<T>(f: impl FnOnce(&Relentless) -> T) -> Result<T, Fatal> {
    let run = match CURRENT.with(|c| c.borrow().last().map(|e| e.run.clone())) {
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
    if let Some(folder) = FOLDER.with(|f| f.borrow().clone()) {
        run = run.folder(folder);
    }
    let run = Arc::new(run);
    OPENED.with(|o| *o.borrow_mut() = Some(run.clone()));
    CURRENT.with(|c| c.borrow_mut().insert(0, Entry::of(run.clone())));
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
    FOLDER.with(|f| *f.borrow_mut() = Some(crate::paths::workflow_folder(std::path::Path::new(source))));
    let outcome = body().ending();
    let run = OPENED.with(|o| o.borrow_mut().take());
    let gone = CURRENT.with(|c| std::mem::take(&mut *c.borrow_mut()));
    drop(gone);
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
