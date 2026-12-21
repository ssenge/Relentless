//! The Rust interpreter of a term: [`Workflow::run`] runs a [`Workflow`] directly on the facade's calls, every
//! shape of it. `seq` runs its items in order, `until` repeats its body while its condition does not hold, `when` is an
//! `if`/`else`, `choice` tries its items in order (each an attempt: a try that fails is rolled back), `attempt` keeps or
//! rolls back, `par` runs its items in forks and merges them in order, `each` runs its body once per item of a list. The
//! atoms are in [`atoms`].
//!
//! A term is MET or not (`Ok(true)` / `Ok(false)`); an abort (a ceiling, `rlt stop`, a precondition that does not hold, a
//! name nothing resolves) is an `Err` that ends the whole term. Every atom is an attempt of its own (kept when it is met and
//! nothing regressed, else rolled back) unless a `choice` or an `attempt` spans it. A workflow file of the loop shape or
//! the process shape is LOWERED onto the loop engine or the runner (`workflow::term`); every other shape runs here, the
//! general case those two shapes are special cases of.

mod atoms;

pub(crate) use atoms::{atom_name, foreign_keys};

use std::collections::BTreeMap;

use super::{Fatal, Relentless};
use crate::core::model::Evaluator;
use crate::driver::AttemptOutcome;
use crate::workflow::runner::format::{Items, Parallel, TargetKind};
use crate::workflow::term::node::SeqHead;
use crate::workflow::modules::{Module, Modules};
use crate::workflow::term::{Condition, Conditions, Import, Workflow};

/// What the names of a term resolve to beside the files: atoms by name ([`Workflow::Ref`], a workflow file's `atoms:`) and
/// the evaluators the run declares (in a condition or a postcondition). An evaluator not here is its file.
#[derive(Clone, Default)]
pub(in crate::driver) struct Named {
    evaluators: BTreeMap<String, Evaluator>,
    atoms: BTreeMap<String, Workflow>,
    /// the modules an [`Workflow::Import`] names, and what was wrong with them when they were given
    modules: Modules,
    module_problems: Vec<crate::problem::Problem>,
    /// the roles an agent atom names (`roles:`); none: the defaults
    roles: Option<crate::workflow::RolesSpec>,
}

/// How a condition's evaluators are asked: as the work's evaluators (held at the next attempt) or as conditions that only
/// say which way the flow goes ([`Relentless::condition`]).
#[derive(Clone, Copy)]
enum Ask {
    Evaluate,
    Condition,
}

/// Whether an attempt landed what it decided on: kept, or nothing to keep.
fn kept(o: AttemptOutcome) -> bool {
    matches!(o, AttemptOutcome::Kept | AttemptOutcome::Nothing)
}

impl Relentless {
    /// The evaluators a workflow file's `evaluators:` declares (a command, a metric, a score: what has no file), by their
    /// names (the last of a name wins). Any other name is its evaluator's file ([`Self::named_evaluator`]).
    pub fn evaluators(mut self, evaluators: impl IntoIterator<Item = Evaluator>) -> Relentless {
        self.named.evaluators.extend(evaluators.into_iter().map(|e| (e.name.clone(), e)));
        self
    }

    /// The named atoms a [`Workflow::Ref`] names: a workflow file's `atoms:`.
    pub(crate) fn atoms<S: Into<String>>(mut self, atoms: impl IntoIterator<Item = (S, Workflow)>) -> Relentless {
        self.named.atoms.extend(atoms.into_iter().map(|(k, w)| (k.into(), w)));
        self
    }

    /// The roles an agent atom names with `role` (a workflow file's `roles:`); none given: [`Roles::defaults`] from the
    /// agents installed here.
    ///
    /// [`Roles::defaults`]: crate::workflow::Roles::defaults
    pub fn roles(mut self, roles: crate::workflow::RolesSpec) -> Relentless {
        self.named.roles = Some(roles);
        self
    }

    /// The run's roles: the ones given ([`Self::roles`], read from the project), else the defaults.
    pub(crate) fn run_roles(&self) -> anyhow::Result<crate::workflow::Roles> {
        match &self.named.roles {
            Some(spec) => crate::workflow::Roles::of(spec, &self.dir),
            None => crate::workflow::Roles::defaults(),
        }
    }

    /// The modules the workflow imports from (a workflow file's `modules:`): their exports are what an import names
    /// (`<module>.<export>`); a dependency none of them is named after is loaded from its path.
    pub fn modules(mut self, modules: impl IntoIterator<Item = Module>) -> Relentless {
        (self.named.modules, self.named.module_problems) = Modules::of(modules);
        self
    }

    /// The export `name` of one of [`Self::modules`]: the import with the term it stands for; the `Err` says why there is none.
    pub(crate) fn import(&self, name: impl Into<Import>) -> Result<Workflow, Fatal> {
        let problems = if self.named.module_problems.is_empty() {
            match self.named.modules.import(&name.into()) {
                Ok(w) => return Ok(w),
                Err(p) => p,
            }
        } else {
            self.named.module_problems.clone()
        };
        Err(Fatal::from_message(problems.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))
    }

    /// The static check of `w` before running it ([`crate::check::term::workflow`]): its names resolved as
    /// [`Self::run_term`] resolves them, what its outermost term `reads` as what it takes from outside. Nothing runs.
    pub(crate) fn check(&self, w: &Workflow) -> Vec<crate::check::term::Finding> {
        let scope = crate::check::term::Scope {
            inputs: crate::check::term::inputs_of(w),
            atoms: self.named.atoms.clone(),
            evaluators: self.named.evaluators.keys().cloned().collect(),
            project: self.dir.clone(),
            folder: Some(self.base()),
            modules: self.named.modules.clone(),
            ..Default::default()
        };
        let given = self.named.module_problems.iter().cloned();
        let mut findings: Vec<_> = given.map(|problem| crate::check::term::Finding { severity: crate::check::term::Severity::Error, problem }).collect();
        findings.extend(crate::check::term::workflow(w, &scope));
        findings
    }

    /// Run the term `w` on this instance: whether it is met, or the `Err` that ended it. Every shape runs; a key of an
    /// atom this interpreter has no meaning for (a critic, a gate's owner) is an `Err` naming it.
    pub(crate) fn run_term(&self, w: &Workflow) -> Result<bool, Fatal> {
        match w {
            Workflow::Ref(name) => {
                let named = self.named.atoms.get(name).cloned();
                let term = named.ok_or_else(|| Fatal::from_message(format!("no atom named `{name}` under `atoms:`")))?;
                self.run_term(&term)
            }
            Workflow::Seq { head, items } => self.term_seq(head, items),
            Workflow::Until { condition, body, max } => self.term_until(condition, body, *max),
            Workflow::When { condition, body, otherwise } => self.term_when(condition, body, otherwise.as_deref()),
            Workflow::Choice { items } => self.spanning(|r| r.term_choice(items)),
            Workflow::Attempt { body, keep_if } => self.spanning(|r| r.term_attempt(body, keep_if.as_ref())),
            Workflow::Par { lanes, items, .. } => self.term_par(lanes.as_ref(), items.iter().map(|i| (BTreeMap::new(), i)).collect()),
            Workflow::Each { lanes, items_source, body, .. } => self.term_each(lanes.as_ref(), items_source, body),
            Workflow::Import(imp) => self.term_import(imp),
            Workflow::Block(reason) => Err(Fatal::Blocked(reason.clone())),
            Workflow::Direct(f) => direct(f),
            atom => self.term_atom(atom),
        }
    }

    /// `work` as the span of one attempt it decides itself: the atoms inside it are not attempts of their own.
    fn spanning(&self, work: impl FnOnce(&Self) -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        self.spans.set(self.spans.get() + 1);
        let met = work(self);
        self.spans.set(self.spans.get() - 1);
        met
    }

    /// The items in order, the phase's `before` commands before them and its `after` commands after: the first unmet ends it.
    fn term_seq(&self, head: &SeqHead, items: &[Workflow]) -> Result<bool, Fatal> {
        let name = head.id.as_deref().unwrap_or("seq");
        if !self.term_commands(name, "before", &head.before)? {
            return Ok(false);
        }
        for item in items {
            if !self.run_term(item)? {
                return Ok(false);
            }
        }
        self.term_commands(name, "after", &head.after)
    }

    /// The body again while `c` does not hold, at most `max` times (none: until it holds or a ceiling ends the run).
    fn term_until(&self, c: &Condition, body: &Workflow, max: Option<u32>) -> Result<bool, Fatal> {
        let mut done = 0;
        loop {
            if self.holds(c.as_str(), Ask::Evaluate)? {
                return Ok(true);
            }
            if max.is_some_and(|m| done >= m) {
                return Ok(false);
            }
            self.check_limits()?;
            self.run_term(body)?;
            done += 1;
        }
    }

    /// The body when every condition holds, else `otherwise` (none: nothing to do, which is met).
    fn term_when(&self, c: &Conditions, body: &Workflow, otherwise: Option<&Workflow>) -> Result<bool, Fatal> {
        let mut holds = true;
        for expr in c.all() {
            if !self.holds(&expr, Ask::Condition)? {
                holds = false;
                break;
            }
        }
        match (holds, otherwise) {
            (true, _) => self.run_term(body),
            (false, Some(o)) => self.run_term(o),
            (false, None) => Ok(true),
        }
    }

    /// The items in order, each an attempt of its own: the first that is met and is kept ends it; a try that is not met is
    /// rolled back and the next one starts from what the run kept.
    fn term_choice(&self, items: &[Workflow]) -> Result<bool, Fatal> {
        self.settle()?;
        for item in items {
            let met = self.run_term(item)?;
            if !met {
                self.rollback()?;
            } else if kept(self.attempt()?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The body as one attempt: kept when `keep_if` holds (none: when the body is met), else rolled back.
    fn term_attempt(&self, body: &Workflow, keep_if: Option<&Condition>) -> Result<bool, Fatal> {
        self.settle()?;
        let met = self.run_term(body)?;
        let keep = match keep_if {
            Some(c) => self.holds(c.as_str(), Ask::Evaluate)?,
            None => met,
        };
        if keep {
            return Ok(kept(self.attempt()?));
        }
        self.rollback()?;
        Ok(false)
    }

    /// The body once per item of the list `src` names, the item's variables (`item`, `item.<field>`) set for it: one after
    /// the other (the first unmet ends it), or with `lanes` in forks like a `par`.
    fn term_each(&self, lanes: Option<&Parallel>, src: &Items, body: &Workflow) -> Result<bool, Fatal> {
        let file = crate::core::vars::render(&src.file, &self.vars.borrow()).map_err(Fatal::from_message)?;
        let items = crate::workflow::runner::run::items_in(&self.dir, &file, src).map_err(Fatal::from_message)?;
        if lanes.is_some() {
            return self.term_par(lanes, items.into_iter().map(|i| (i.vars, body)).collect());
        }
        for item in items {
            let saved = self.vars.borrow().clone();
            self.vars.borrow_mut().extend(item.vars);
            let met = self.run_term(body);
            *self.vars.borrow_mut() = saved;
            if !met? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The items at once, each in a fork of its own with its variables, `lanes.max` at a time, then merged in their order:
    /// met when every one is. With `fail_fast`, an unmet or failed lane starts no more. A lane's `Err` ends the term after
    /// the running lanes end; the forks not merged are discarded.
    fn term_par(&self, lanes: Option<&Parallel>, items: Vec<(BTreeMap<String, String>, &Workflow)>) -> Result<bool, Fatal> {
        if lanes.is_some_and(|l| l.target.kind != TargetKind::Local) {
            return Err(Fatal::from_message("the Rust interpreter runs lanes as threads of this process (`lanes.target`)".into()));
        }
        self.settle()?;
        let seed = self.fork_seed.borrow().clone();
        *self.fork_seed.borrow_mut() = seed.iter().chain(lanes.map_or(&[][..], |l| &l.seed[..])).cloned().collect();
        let forks: Result<Vec<Relentless>, Fatal> = items.iter().map(|_| self.fork()).collect();
        *self.fork_seed.borrow_mut() = seed;
        let mut forks = forks?;
        for (fork, (vars, _)) in forks.iter_mut().zip(&items) {
            fork.vars.borrow_mut().extend(vars.clone());
        }
        let at_once = lanes.map_or(items.len(), |l| l.max.max(1)).max(1);
        let fail_fast = lanes.is_some_and(|l| l.fail_fast);
        let mut results: Vec<Result<bool, Fatal>> = Vec::new();
        for (chunk, work) in forks.chunks_mut(at_once).zip(items.chunks(at_once)) {
            results.extend(std::thread::scope(|s| {
                let running: Vec<_> = chunk.iter_mut().zip(work).map(|(f, (_, w))| s.spawn(move || lane(f, w))).collect();
                running.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(Fatal::from_message("a lane panicked".into())))).collect::<Vec<_>>()
            }));
            if fail_fast && results.iter().any(|r| !matches!(r, Ok(true))) {
                break;
            }
        }
        let ran = results.len();
        let mut met = ran == forks.len();
        for (fork, result) in forks.into_iter().zip(results) {
            met &= result?;
            self.merge(fork)?;
        }
        Ok(met)
    }

    /// The term an import stands for (resolved now if it was not), with its `with:` variables set for it; then the slots'
    /// postcondition its export left for after it (an export that is an atom took them into its own).
    fn term_import(&self, imp: &Import) -> Result<bool, Fatal> {
        let now;
        let imp = if imp.resolved.is_some() {
            imp
        } else {
            now = self.import(imp.clone())?;
            let Workflow::Import(i) = &now else { unreachable!("an import resolves to an import") };
            i.as_ref()
        };
        let term = imp.resolved.as_deref().expect("resolved");
        let saved = self.vars.borrow().clone();
        for (k, v) in &imp.with {
            let v = crate::core::vars::render(v, &saved).map_err(Fatal::from_message)?;
            self.vars.borrow_mut().insert(k.clone(), v);
        }
        let met = self.run_term(term);
        *self.vars.borrow_mut() = saved;
        Ok(met? && self.term_postcondition(&imp.slots.postcondition)?)
    }

    /// Attempt what this instance staged, so the next work starts a span of its own (a choice's try, an attempt, a fork).
    fn settle(&self) -> Result<(), Fatal> {
        if self.unattempted_span().is_some() {
            self.attempt()?;
        }
        Ok(())
    }

    /// Whether the condition `expr` holds now: each evaluator it names asked afresh (the world may have changed since it
    /// was last asked), then the expression read over their evaluations. An evaluator that cannot tell is an `Err`.
    fn holds(&self, expr: &str, ask: Ask) -> Result<bool, Fatal> {
        crate::core::contract::holds(expr, |name| {
            let mut evaluator = self.named_evaluator(name).map_err(|e| e.to_string())?;
            let evaluation = self.ask_afresh(&evaluator, ask);
            if let Some(error) = evaluation.error() {
                return Err(format!("`{name}` can't tell: {error}"));
            }
            evaluator.apply(evaluation);
            Ok(evaluator)
        })
        .map_err(|e| Fatal::from_message(format!("condition `{expr}`: {e}")))
    }

    /// `j`'s evaluation, run again even when this window asked it already.
    fn ask_afresh(&self, j: &Evaluator, ask: Ask) -> crate::core::model::Evaluation {
        self.evaluations.borrow_mut().remove(&j.name);
        match ask {
            Ask::Evaluate => self.evaluate(j),
            Ask::Condition => self.condition(j),
        }
    }

    /// The evaluator named `name`: one the run declares ([`Relentless::evaluators`]), else its file ([`file_evaluator`]).
    pub(crate) fn named_evaluator(&self, name: &str) -> Result<Evaluator, Fatal> {
        if let Some(e) = self.named.evaluators.get(name) {
            return Ok(e.clone());
        }
        file_evaluator(name, &self.base(), &self.dir)
    }
}

/// The evaluator `name` from its file: a path in the workflow's folder `base` (one with a `/` or an extension, or an
/// absolute one: a module's, rebased to its folder, named after its stem), else `evaluators/<name>.sh` or `.md` in `base`,
/// else in the `project`'s `rlt/evaluators/`.
pub(crate) fn file_evaluator(name: &str, base: &std::path::Path, project: &std::path::Path) -> Result<Evaluator, Fatal> {
    let path = std::path::Path::new(name);
    let shown = if path.is_absolute() { path.file_stem().and_then(|s| s.to_str()).unwrap_or(name) } else { name };
    match crate::core::evaluators::resolve_any(name, base, project).map_err(Fatal::Other)? {
        crate::core::model::EvaluatorKind::Llm { path, .. } => Ok(Evaluator::rubric(shown, path)),
        crate::core::model::EvaluatorKind::Script { path } => Ok(Evaluator::script(shown, path)),
        _ => Err(Fatal::from_message(format!("evaluator `{name}`: a file is a script or a rubric"))),
    }
}

/// A direct-style function in a term's place, run as it is on the run made current: met when it returns `Ok`, not met
/// when it was not met; any other ending ends the term.
fn direct(f: &crate::workflow::term::node::Direct) -> Result<bool, Fatal> {
    // shortcut: the function runs on the thread's current run, so inside a `par` lane (a fork on another thread) its
    // `.run()` calls open the default run; make the fork current there when a lane needs one
    match (f.0)() {
        Ok(()) => Ok(true),
        Err(Fatal::Unmet(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// One lane of a `par`: the term on its fork, then the fork's attempt, so the merge takes what it kept.
fn lane(fork: &mut Relentless, w: &Workflow) -> Result<bool, Fatal> {
    let met = fork.run_term(w)?;
    fork.settle()?;
    Ok(met)
}
