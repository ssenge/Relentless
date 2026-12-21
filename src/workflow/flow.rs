//! A workflow run (A-27, A-29): rlt, plus where the run starts and ends, the atoms it reached, its history,
//! the checks around every atom, and a scratch folder outside the project for the files an atom's brief names,
//! removed when the run ends.

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::path::{Path, PathBuf};

use anyhow::anyhow;

use super::git::{before, commit, git};
use super::history::{History, DEFAULT};
use crate::core::model::Evaluator;
use crate::driver::{Relentless, Fatal, Atom};
use crate::plugin::RunOutcome;

/// Where a run starts and ends: `--from <step> [--note <text> | --note-file <file> [--decided]] [--reset]
/// [--until <step>] [--reentries <n>]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    /// the key of the atom the run starts at; the atoms before it are skipped.
    pub from: Option<String>,
    /// what a later atom found wrong with the `from` atom's result: it leads that atom's brief.
    pub note: Option<String>,
    /// take back what the `from` atom and every later atom changed, instead of refreshing it.
    pub reset: bool,
    /// the key of the atom after which the run ends, done.
    pub until: Option<String>,
    /// how often the repair already sent this run back.
    pub reentries: u32,
    /// the note is what humans decided at an approval, not a fault a later atom found: the `from` atom
    /// adjusts its result to it, and a result it doesn't concern stays unchanged.
    pub decided: bool,
}

impl Run {
    /// The run's flags among `args` (the program's arguments); other arguments are the driver's.
    pub fn from_args(args: &[String]) -> anyhow::Result<Run> {
        let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
        // `--note-file`: a note no shell has to quote (an apostrophe in a quoted `--note` broke a start silently)
        let note = match (value("--note"), value("--note-file")) {
            (Some(_), Some(_)) => anyhow::bail!("--note and --note-file: give one"),
            (None, Some(file)) => Some(std::fs::read_to_string(&file)
                .map_err(|e| anyhow!("reading --note-file {file}: {e}"))?.trim().to_string()),
            (note, None) => note,
        };
        let run = Run { from: value("--from"), note, reset: args.iter().any(|a| a == "--reset"),
                        until: value("--until"),
                        reentries: value("--reentries").and_then(|n| n.parse().ok()).unwrap_or(0),
                        decided: args.iter().any(|a| a == "--decided") };
        if run.note.is_some() && run.from.is_none() {
            anyhow::bail!("--note needs --from");
        }
        if run.decided && run.note.is_none() {
            anyhow::bail!("--decided needs --note");
        }
        Ok(run)
    }

    /// The flags that take a value, so a driver can tell its own positional arguments from them.
    pub const VALUED: [&'static str; 8] = ["--from", "--note", "--note-file", "--until", "--reentries", "--brief", "--columns", "--only-with"];
}

/// When an atom's checks run: before its work, or after it, before its own evaluators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Before,
    After,
}

type Hooks = Box<dyn Fn(&Flow, &str, When) -> Vec<Evaluator>>;
type OnStart = Box<dyn Fn(&Flow, &str) -> Result<(), String>>;

/// A rule over the repair's proposals: (the failed atom, the atom to re-enter) → go ahead without a human's yes.
pub(crate) type Trust = dyn Fn(&str, &str) -> bool;
/// What a failed atom must keep to, as the driver knows it (its scope, its rubric): the repair too.
pub(crate) type Constraints = dyn Fn(&Flow, &str) -> Option<String>;
/// The checks a repair in place must pass, as the driver knows them: given the failed atom and the commit
/// before the repair, the evaluators that run after it (an unmet one rejects the repair).
pub(crate) type FixChecks = dyn Fn(&Flow, &str, &str) -> Vec<Evaluator>;

/// A workflow run on rlt: what every block of [`super`] works through.
pub struct Flow {
    rlt: std::sync::Arc<Relentless>,
    project: PathBuf,
    /// where the run starts and ends.
    pub run: Run,
    started: Cell<bool>,
    scratch: PathBuf,
    seen: RefCell<Vec<String>>,
    history: History,
    pub(crate) own: Vec<String>,
    hooks: Option<Hooks>,
    on_start: Option<OnStart>,
    pub(crate) repair: Option<(Atom, u32)>,
    /// how often the repair repaired a failure in place in this run; with the re-entries, within its limit.
    pub(crate) fixes: Cell<u32>,
    /// which of the repair's proposals go ahead without a human's yes: (the failed atom, the atom to re-enter).
    pub(crate) trusted: Option<Box<Trust>>,
    /// the keys of every step the driver has, in order, built or not: where `--until` lies among them.
    order: Vec<String>,
    /// what a failed atom must keep to, for the repair's brief.
    pub(crate) constraints: Option<Box<Constraints>>,
    /// the checks a repair in place must pass before the failed atom goes on.
    pub(crate) fix_checks: Option<Box<FixChecks>>,
    /// how many `choice`s and `attempt`s of a term are running: inside one, an atom is no attempt of its own
    pub(crate) spans: Cell<u32>,
    /// how many combinators that take an unmet atom (`choice`, `until`, `attempt`) are running: inside one, a failed
    /// atom is unmet (`Fatal::Unmet`), not a failure the repair takes
    pub(crate) handled: Cell<u32>,
}

impl Drop for Flow {
    /// Removes the run's scratch folder, however the run ended: what an atom left there was for this run.
    fn drop(&mut self) {
        super::scratch::remove(&self.scratch);
    }
}

impl Deref for Flow {
    type Target = Relentless;
    fn deref(&self) -> &Relentless {
        &self.rlt
    }
}

impl Flow {
    /// The lanes of a block ran its children `keys`: the run has passed them (an `--until` naming one is reached), and has begun when
    /// `--from` named one (the lanes' own flows saw it, this one did not).
    pub fn passed(&self, keys: &[String]) {
        self.seen.borrow_mut().extend(keys.iter().cloned());
        if self.run.from.as_deref().is_some_and(|f| keys.iter().any(|k| k == f)) {
            self.started.set(true);
        }
    }

    /// Whether the run has come to its `--from` (a run without one has begun at once).
    pub fn began(&self) -> bool {
        self.started.get()
    }

    /// The run has begun: a step runs whatever `--from` says. For a lane whose run had begun when it started the lanes: without it
    /// a run started before the lanes (`--from <an earlier step>`) never reached a step a lane holds, and the lane ended done
    /// having run nothing.
    pub fn begin(&self) {
        self.started.set(true);
    }

    /// A run of `rlt` in its project, starting and ending as `run` says.
    /// The repair's count of re-entries and repairs goes on from the processes of the run before this one.
    pub fn new(rlt: impl Into<std::sync::Arc<Relentless>>, mut run: Run) -> Flow {
        let rlt = rlt.into();
        let project = rlt.dir().to_path_buf();
        // under the project's worker half, where a confined or containerised worker can write what its brief names
        let base = crate::paths::rlt_dir(&project).join("flow");
        let scratch = super::scratch::folder(&base);
        super::scratch::sweep(&base);
        let (reentries, fixes) = super::repair::spent_before(&project, &run);
        run.reentries = reentries;
        Flow { started: Cell::new(run.from.is_none()), history: History::new(&project, DEFAULT), project, run,
               scratch, seen: RefCell::new(vec![]), own: vec![], hooks: None, on_start: None, repair: None,
               fixes: Cell::new(fixes), trusted: None, order: vec![], constraints: None, fix_checks: None, rlt,
               spans: Cell::new(0), handled: Cell::new(0) }
    }

    /// The history in `path` (relative to the project) instead of `rlt/private/steps.jsonl`.
    pub fn history(mut self, path: impl AsRef<Path>) -> Flow {
        self.history = History::new(&self.project, path);
        self
    }

    /// Files a `--reset` never takes back: the humans' own, the run's records.
    pub fn own<I: IntoIterator<Item = S>, S: Into<String>>(mut self, paths: I) -> Flow {
        self.own.extend(paths.into_iter().map(Into::into));
        self
    }

    /// The checks around every atom: `f(flow, atom, when)`; each evaluation is recorded (kind `hook`), and an
    /// unmet one fails the atom (before: without its work; after: before its own evaluators read the result).
    pub fn hooks(mut self, f: impl Fn(&Flow, &str, When) -> Vec<Evaluator> + 'static) -> Flow {
        self.hooks = Some(Box::new(f));
        self
    }

    /// The keys of all the driver's steps in order, those it doesn't build or run included: a run `--until` a
    /// atom ends before the first atom after it, though the atoms up to it never come (not built, skipped).
    pub fn order<I: IntoIterator<Item = S>, S: Into<String>>(mut self, keys: I) -> Flow {
        self.order = keys.into_iter().map(Into::into).collect();
        self
    }

    /// What failed atom `name` must keep to, `f(flow, name)` (the files it may change, the rubric it is reviewed
    /// by): the repair's brief carries it, so a repair in place doesn't fail on another of the atom's rules.
    pub fn constraints(mut self, f: impl Fn(&Flow, &str) -> Option<String> + 'static) -> Flow {
        self.constraints = Some(Box::new(f));
        self
    }

    /// The checks a repair in place must pass, `f(flow, name, base)` (the failed atom, the commit before the repair):
    /// run after the atom is verified again and met; an unmet one rejects the repair, which counts against the limit
    /// and whose evaluation goes into the next attempt's brief.
    pub fn fix_checks(mut self, f: impl Fn(&Flow, &str, &str) -> Vec<Evaluator> + 'static) -> Flow {
        self.fix_checks = Some(Box::new(f));
        self
    }

    /// Names the key of each step: `(name, key)` pairs. A step's key is what `--from` and `--until` name, what
    /// the history, `refs/rlt/before/<key>` and the repair's re-entries go by; an atom not named here has
    /// its name's first word. A workflow file names each atom's id.
    pub fn keys<I: IntoIterator<Item = (S, T)>, S: AsRef<str>, T: AsRef<str>>(self, pairs: I) -> Flow {
        for (name, key) in pairs {
            self.history.name_key(name.as_ref(), key.as_ref());
        }
        self
    }

    /// The name atom `key` was named for, else the key itself.
    pub(crate) fn name_for(&self, key: &str) -> String {
        self.history.name_of(key).unwrap_or_else(|| key.to_string())
    }

    /// Names the key of one more atom while the run goes on (the instances of a loop come with its items).
    pub fn name_key(&self, name: &str, key: &str) {
        self.history.name_key(name, key);
    }

    /// The key of atom `name`: the one named for it ([`Flow::keys`]), else its first word.
    pub fn key_of(&self, name: &str) -> String {
        self.history.key_of(name)
    }

    /// Whether atom `name` comes after atom `until` in the driver's order (false when either isn't in it).
    fn past(&self, name: &str, until: &str) -> bool {
        let at = |k: &str| self.order.iter().position(|o| o == k);
        matches!((at(&self.key_of(name)), at(until)), (Some(n), Some(u)) if n > u)
    }

    /// What the driver does when an atom starts (e.g. checks between phases); an error fails the atom.
    pub fn on_start(mut self, f: impl Fn(&Flow, &str) -> Result<(), String> + 'static) -> Flow {
        self.on_start = Some(Box::new(f));
        self
    }

    /// The run this flow runs on, shared (a lane's thread makes it current there).
    pub fn relentless(&self) -> std::sync::Arc<Relentless> {
        self.rlt.clone()
    }

    /// The project folder.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// The run's history.
    pub fn log(&self) -> &History {
        &self.history
    }

    /// The keys of the atoms this run reached, in order.
    pub fn seen(&self) -> Vec<String> {
        self.seen.borrow().clone()
    }

    /// Records one event of atom `name` (kind `done`, `tool`, `skipped`, …), written at the next boundary.
    pub fn record(&self, name: &str, kind: &str, met: bool, rationale: &str) {
        self.history.defer(name, kind, met, rationale);
    }

    /// Writes the history's pending entries and commits it.
    pub fn flush(&self) -> Result<(), Fatal> {
        self.history.flush()?;
        Ok(self.history.commit()?)
    }

    /// Whether atom `name` runs: the run reached its `from` atom and not past its `until` atom. An atom that
    /// runs marks where the base branch stands (`refs/rlt/before/<key>`), so a later `--reset` can go back.
    /// Past its `until` without having come to its `from`, the run ran nothing and halts.
    pub fn runs(&self, name: &str) -> Result<bool, Fatal> {
        if let Some(until) = &self.run.until {
            if (self.seen.borrow().contains(until) && self.key_of(name) != *until) || self.past(name, until) {
                if !self.started.get() {
                    // ended as done, a `--from` no step has (a typo, a step not built) would pass having run nothing
                    let from = self.run.from.as_deref().unwrap_or_default();
                    return self.halt(format!("--from {from}: the run came to no step {from} before its --until {until}"))
                        .map(|()| false);
                }
                self.flush()?;
                self.rlt.finish_with(RunOutcome::GoalsMet, format!("done up to {until}, as asked (--until)"));
                return Err(Fatal::Ended(RunOutcome::GoalsMet));
            }
        }
        let key = self.key_of(name);
        self.seen.borrow_mut().push(key.clone());
        if self.run.from.as_deref() == Some(key.as_str()) {
            self.started.set(true);
        }
        if !self.started.get() {
            return Ok(false);
        }
        // a pending entry would count as the next session's change, and an atom run again would never be unchanged
        self.flush()?;
        self.history.at(name);
        git(&self.project, &["update-ref", &before(&key), "HEAD"])?;
        if let Some(Err(why)) = self.on_start.as_ref().map(|f| f(self, name)) {
            self.recover(name, &why, &|| Ok(self.on_start.as_ref().and_then(|f| f(self, name).err())))?;
        }
        Ok(true)
    }

    /// Runs the hooks of atom `name` (`when`), recording each evaluation; the unmet ones' rationales joined.
    pub fn check(&self, name: &str, when: When) -> Result<(), String> {
        let which = if when == When::Before { "before" } else { "after" };
        let evaluators = self.hook_evaluators(name, when);
        let failed: Vec<String> = evaluators.iter().filter_map(|j| {
            let evaluation = self.rlt.evaluate(j);
            self.record(name, "hook", evaluation.met(), &format!("{which} {}: {}", j.name, evaluation.rationale()));
            (!evaluation.met()).then(|| format!("{}: {}", j.name, evaluation.rationale()))
        }).collect();
        if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
    }

    /// The hooks of atom `name` (`when`), as the driver gives them.
    pub(crate) fn hook_evaluators(&self, name: &str, when: When) -> Vec<Evaluator> {
        self.hooks.as_ref().map(|f| f(self, name, when)).unwrap_or_default()
    }

    /// The atom with its prompt file as rlt resolves it (relative: under the project's `rlt/`), so the blocks
    /// can read and extend its task.
    pub(crate) fn absolute(&self, step: &Atom) -> Atom {
        match &step.prompt_file {
            Some(f) if Path::new(f).is_relative() => {
                step.clone().prompt_file(self.project.join("rlt").join(f).display().to_string())
            }
            _ => step.clone(),
        }
    }

    /// The rubric evaluator with its file as rlt resolves it (relative: under the project).
    pub(crate) fn absolute_evaluator(&self, evaluator: &Evaluator) -> Evaluator {
        let mut evaluator = evaluator.clone();
        if let crate::core::model::EvaluatorKind::Llm { path, .. } = &mut evaluator.kind {
            if path.is_relative() {
                *path = self.project.join(&*path);
            }
        }
        evaluator
    }

    /// The atom failed: the repair looks for its origin when the run has one (A-30), else the run ends.
    pub fn fail(&self, name: &str, why: &str) -> Result<(), Fatal> {
        super::repair::fail(self, name, why, None)
    }

    /// The atom failed, and `again` evaluators it again (`None`: met now, else why not): the repair may repair the
    /// cause in place (A-35), and when the atom is met then, this returns and the atom goes on. Otherwise as
    /// [`Flow::fail`].
    pub fn recover(&self, name: &str, why: &str, again: super::repair::Again) -> Result<(), Fatal> {
        super::repair::fail(self, name, why, Some(again))
    }

    /// Ends the run with `reason`, which is also the last line the driver prints, to stdout and stderr: a log
    /// that ends with only an exit code leaves the operator digging in the history for why.
    pub fn halt(&self, reason: impl Into<String>) -> Result<(), Fatal> {
        let reason = reason.into();
        let _ = self.flush();
        self.rlt.finish_with(RunOutcome::Halt, reason.clone());
        println!("halt: {reason}");
        eprintln!("halt: {reason}");
        Err(Fatal::Ended(RunOutcome::Halt))
    }

    /// A fresh path for `file` in the run's own folder outside the project: files a brief names.
    pub fn scratch(&self, file: &str) -> Result<PathBuf, Fatal> {
        std::fs::create_dir_all(&self.scratch).map_err(|e| anyhow!("creating {}: {e}", self.scratch.display()))?;
        let path = self.scratch.join(file);
        // a key may hold a `/` (an atom named after its path)
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| anyhow!("creating {}: {e}", dir.display()))?;
        }
        let _ = std::fs::remove_file(&path);
        Ok(path)
    }

    /// An executable script `file` in the scratch folder that runs `command` with its arguments: how a
    /// script evaluator gets a parameter.
    pub fn wrapper(&self, file: &str, command: &str) -> Result<String, Fatal> {
        let path = self.scratch(file)?;
        std::fs::write(&path, format!("#!/bin/sh\nexec {command} \"$@\"\n"))
            .map_err(|e| anyhow!("writing {}: {e}", path.display()))?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| anyhow!("making {} executable: {e}", path.display()))?;
        Ok(path.display().to_string())
    }

    /// A script atom (A-27): `script` does the work and gives the evaluation. Met, what it wrote is committed and
    /// the atom recorded (kind `tool`); unmet, the atom fails, and after the repair in place the script
    /// runs again. After a re-entry, an atom whose `set` (what it reads and writes) is unchanged since its result is
    /// refreshed without running: the script is its own postcondition, and on the same reads it gives the same result.
    pub fn script_atom(&self, name: &str, script: &Evaluator, set: super::ReadSet) -> Result<(), Fatal> {
        if !self.runs(name)? {
            return Ok(());
        }
        if self.refreshed(name, &["tool"], set, &|| None) {
            return self.flush();
        }
        if let Err(why) = self.check(name, When::Before) {
            self.recover(name, &why, &|| Ok(self.check(name, When::Before).err()))?;
        }
        let said = RefCell::new(String::new());
        let attempt = || {
            // asked afresh: an atom run again (an `until`) does its work again
            let evaluation = self.rlt.ask_afresh(script, true);
            said.replace(evaluation.rationale().to_string());
            if evaluation.met() { self.check(name, When::After).err() } else { Some(evaluation.rationale().into()) }
        };
        if let Some(why) = attempt() {
            self.record(name, "tool", false, &why);
            self.recover(name, &why, &|| Ok(attempt()))?;
        }
        commit(&self.project, &["."], name)?;
        self.record(name, "tool", true, &said.borrow());
        self.flush()
    }

    /// Whether atom `name` applies (A-27): `when` (a script) is met. One that doesn't is recorded as skipped
    /// with the reason and costs no session; a condition that errs fails the atom instead of skipping it. The
    /// condition is asked as one ([`Relentless::condition`]): its flip between runs is no regression of the work.
    pub fn applies(&self, name: &str, when: &Evaluator) -> Result<bool, Fatal> {
        if !self.runs(name)? {
            return Ok(false);
        }
        let evaluation = self.rlt.condition(when);
        if let Some(error) = evaluation.error() {
            self.fail(name, &format!("whether it applies can't be told: {error}"))?;
            return Ok(false);
        }
        if !evaluation.met() {
            self.rlt.info(&format!("{name}: skipped, it doesn't apply: {}", evaluation.rationale()));
            self.record(name, "skipped", true, &format!("it doesn't apply: {}", evaluation.rationale()));
        }
        Ok(evaluation.met())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The run's flags come from the arguments; a note needs an atom to go to.
    #[test]
    fn the_run_reads_its_flags_and_leaves_the_rest() {
        let args: Vec<String> = ["proj", "--from", "2.5", "--note", "fix x", "--until", "2.13", "--reentries", "2"]
            .map(String::from).to_vec();
        let run = Run::from_args(&args).unwrap();
        assert_eq!((run.from.as_deref(), run.note.as_deref(), run.until.as_deref(), run.reentries, run.reset),
                   (Some("2.5"), Some("fix x"), Some("2.13"), 2, false));
        assert!(Run::from_args(&["--note".into(), "x".into()]).is_err());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.md");
        std::fs::write(&file, "the client's note: don't\n").unwrap();
        let args = ["--from", "6.13", "--note-file", file.to_str().unwrap()].map(String::from).to_vec();
        assert_eq!(Run::from_args(&args).unwrap().note.as_deref(), Some("the client's note: don't"));
        let both = ["--from", "6.13", "--note", "x", "--note-file", file.to_str().unwrap()].map(String::from).to_vec();
        assert!(Run::from_args(&both).is_err());
        assert_eq!(Run::from_args(&["proj".into()]).unwrap(), Run::default());
    }
}
