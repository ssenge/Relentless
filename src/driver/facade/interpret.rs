//! The Rust interpreter of a term: [`Relentless::run_workflow`] runs a [`Workflow`] directly on the facade's calls, every
//! shape of it. `seq` runs its items in order, `until` repeats its body while its condition does not hold, `when` is an
//! `if`/`else`, `choice` tries its items in order (each an attempt: a try that fails is rolled back), `attempt` keeps or
//! rolls back, `par` runs its items in forks and merges them in order, `each` runs its body once per item of a list. The
//! atoms are in [`atoms`].
//!
//! A term is MET or not (`Ok(true)` / `Ok(false)`); an abort (a ceiling, `rlt stop`, a precondition that does not hold, a
//! name nothing resolves) is an `Err` that ends the whole term. A workflow file is still LOWERED onto the loop engine or the
//! process runner (`workflow::term`); this interpreter is the general case those two shapes are special cases of.

mod atoms;

use std::collections::BTreeMap;

use super::{Fatal, Relentless};
use crate::core::model::Evaluator;
use crate::driver::AttemptOutcome;
use crate::workflow::process::format::{Items, Parallel, TargetKind};
use crate::workflow::term::node::SeqHead;
use crate::workflow::modules::{Module, Modules};
use crate::workflow::term::{Condition, Conditions, Import, Workflow};

/// What the names of a term resolve to beside the project's files: atoms by name ([`Workflow::Ref`]) and evaluators by
/// name (in a condition or a postcondition). An evaluator not here is looked up in `rlt/evaluators/` (`<name>.sh`, `.md`).
#[derive(Clone, Default)]
pub(in crate::driver) struct Named {
    evaluators: BTreeMap<String, Evaluator>,
    atoms: BTreeMap<String, Workflow>,
    /// the modules an [`Workflow::Import`] names, and what was wrong with them when they were given
    modules: Modules,
    module_problems: Vec<crate::problem::Problem>,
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
    /// The evaluators a term's conditions and postconditions may name, by their names (the last of a name wins). A name
    /// not given here is looked up in the project's `rlt/evaluators/`.
    pub fn evaluators(mut self, evaluators: impl IntoIterator<Item = Evaluator>) -> Relentless {
        self.named.evaluators.extend(evaluators.into_iter().map(|e| (e.name.clone(), e)));
        self
    }

    /// The named terms a [`Workflow::Ref`] may name (a workflow file's `atoms:`).
    pub fn atoms<S: Into<String>>(mut self, atoms: impl IntoIterator<Item = (S, Workflow)>) -> Relentless {
        self.named.atoms.extend(atoms.into_iter().map(|(k, w)| (k.into(), w)));
        self
    }

    /// The modules the workflow imports from (a workflow file's `modules:`): their exports are what an import names
    /// (`<module>.<export>`); a dependency none of them is named after is loaded from its path.
    pub fn modules(mut self, modules: impl IntoIterator<Item = Module>) -> Relentless {
        (self.named.modules, self.named.module_problems) = Modules::of(modules);
        self
    }

    /// The export `name` (`"greet.hello"`, or an [`Import`] with its variables and slots) of one of [`Self::modules`]: the
    /// import with the term it stands for, to run with [`Self::run_workflow`]; the `Err` says why there is none.
    pub fn import(&self, name: impl Into<Import>) -> Result<Workflow, Fatal> {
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
    /// [`Self::run_workflow`] resolves them (the atoms and evaluators given here, then the project's evaluator files), and
    /// `inputs` as the globs the workflow takes from outside. Nothing runs.
    pub fn check<S: Into<String>>(&self, w: &Workflow, inputs: impl IntoIterator<Item = S>) -> Vec<crate::check::term::Finding> {
        let scope = crate::check::term::Scope {
            inputs: inputs.into_iter().map(Into::into).collect(),
            atoms: self.named.atoms.clone(),
            evaluators: self.named.evaluators.keys().cloned().collect(),
            project: self.dir.clone(),
            modules: self.named.modules.clone(),
            ..Default::default()
        };
        let given = self.named.module_problems.iter().cloned();
        let mut findings: Vec<_> = given.map(|problem| crate::check::term::Finding { severity: crate::check::term::Severity::Error, problem }).collect();
        findings.extend(crate::check::term::workflow(w, &scope));
        findings
    }

    /// Run the term `w` on this instance: whether it is met, or the `Err` that ended it. Every shape runs; a key of an
    /// atom this interpreter has no meaning for (a critic, a role by name, a gate's owner) is an `Err` naming it.
    pub fn run_workflow(&mut self, w: &Workflow) -> Result<bool, Fatal> {
        match w {
            Workflow::Ref(name) => {
                let named = self.named.atoms.get(name).cloned();
                let term = named.ok_or_else(|| Fatal::from_message(format!("no atom named `{name}` (give it with `Relentless::atoms`)")))?;
                self.run_workflow(&term)
            }
            Workflow::Seq { head, items } => self.term_seq(head, items),
            Workflow::Until { condition, body, max } => self.term_until(condition, body, *max),
            Workflow::When { condition, body, otherwise } => self.term_when(condition, body, otherwise.as_deref()),
            Workflow::Choice { items, until } => self.term_choice(items, until.as_ref()),
            Workflow::Attempt { body, keep_if } => self.term_attempt(body, keep_if.as_ref()),
            Workflow::Par { lanes, items, .. } => self.term_par(lanes.as_ref(), items.iter().map(|i| (BTreeMap::new(), i)).collect()),
            Workflow::Each { lanes, items_source, body, .. } => self.term_each(lanes.as_ref(), items_source, body),
            Workflow::Import(imp) => self.term_import(imp),
            atom => self.term_atom(atom),
        }
    }

    /// The items in order, the phase's `pre` commands before them and its `post` commands after: the first unmet ends it.
    fn term_seq(&mut self, head: &SeqHead, items: &[Workflow]) -> Result<bool, Fatal> {
        let name = head.id.as_deref().unwrap_or("seq");
        if !self.term_commands(name, "pre", &head.pre)? {
            return Ok(false);
        }
        for item in items {
            if !self.run_workflow(item)? {
                return Ok(false);
            }
        }
        self.term_commands(name, "post", &head.post)
    }

    /// The body again while `c` does not hold, at most `max` times (none: until it holds or a ceiling ends the run).
    fn term_until(&mut self, c: &Condition, body: &Workflow, max: Option<u32>) -> Result<bool, Fatal> {
        let mut done = 0;
        loop {
            if self.holds(c.as_str(), Ask::Evaluate)? {
                return Ok(true);
            }
            if max.is_some_and(|m| done >= m) {
                return Ok(false);
            }
            self.check_limits()?;
            self.run_workflow(body)?;
            done += 1;
        }
    }

    /// The body when every condition holds, else `otherwise` (none: nothing to do, which is met).
    fn term_when(&mut self, c: &Conditions, body: &Workflow, otherwise: Option<&Workflow>) -> Result<bool, Fatal> {
        let mut holds = true;
        for expr in c.all() {
            if !self.holds(&expr, Ask::Condition)? {
                holds = false;
                break;
            }
        }
        match (holds, otherwise) {
            (true, _) => self.run_workflow(body),
            (false, Some(o)) => self.run_workflow(o),
            (false, None) => Ok(true),
        }
    }

    /// The items in order, each an attempt of its own: the first that is met (and meets `until`, if given) and is kept
    /// ends it; a try that is not met is rolled back and the next one starts from what the run kept.
    fn term_choice(&mut self, items: &[Workflow], until: Option<&Condition>) -> Result<bool, Fatal> {
        self.settle()?;
        for item in items {
            let met = self.run_workflow(item)? && until.map_or(Ok(true), |c| self.holds(c.as_str(), Ask::Evaluate))?;
            if !met {
                self.rollback()?;
            } else if kept(self.attempt()?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The body as one attempt: kept when `keep_if` holds (none: when the body is met), else rolled back.
    fn term_attempt(&mut self, body: &Workflow, keep_if: Option<&Condition>) -> Result<bool, Fatal> {
        self.settle()?;
        let met = self.run_workflow(body)?;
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
    fn term_each(&mut self, lanes: Option<&Parallel>, src: &Items, body: &Workflow) -> Result<bool, Fatal> {
        let file = crate::core::vars::render(&src.file, &self.vars).map_err(Fatal::from_message)?;
        let items = crate::workflow::process::run::items_in(&self.dir, &file, src).map_err(Fatal::from_message)?;
        if lanes.is_some() {
            return self.term_par(lanes, items.into_iter().map(|i| (i.vars, body)).collect());
        }
        for item in items {
            let saved = self.vars.clone();
            self.vars.extend(item.vars);
            let met = self.run_workflow(body);
            self.vars = saved;
            if !met? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The items at once, each in a fork of its own with its variables, `lanes.max` at a time, then merged in their order:
    /// met when every one is. With `fail_fast`, an unmet or failed lane starts no more. A lane's `Err` ends the term after
    /// the running lanes end; the forks not merged are discarded.
    fn term_par(&mut self, lanes: Option<&Parallel>, items: Vec<(BTreeMap<String, String>, &Workflow)>) -> Result<bool, Fatal> {
        if lanes.is_some_and(|l| l.target.kind != TargetKind::Local) {
            return Err(Fatal::from_message("the Rust interpreter runs lanes as threads of this process (`lanes.target`)".into()));
        }
        self.settle()?;
        let seed = std::mem::take(&mut self.fork_seed);
        self.fork_seed = seed.iter().chain(lanes.map_or(&[][..], |l| &l.seed[..])).cloned().collect();
        let forks: Result<Vec<Relentless>, Fatal> = items.iter().map(|_| self.fork()).collect();
        self.fork_seed = seed;
        let mut forks = forks?;
        for (fork, (vars, _)) in forks.iter_mut().zip(&items) {
            fork.vars.extend(vars.clone());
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
    fn term_import(&mut self, imp: &Import) -> Result<bool, Fatal> {
        let now;
        let imp = if imp.resolved.is_some() {
            imp
        } else {
            now = self.import(imp.clone())?;
            let Workflow::Import(i) = &now else { unreachable!("an import resolves to an import") };
            i.as_ref()
        };
        let term = imp.resolved.as_deref().expect("resolved");
        let saved = self.vars.clone();
        for (k, v) in &imp.with {
            let v = crate::core::vars::render(v, &saved).map_err(Fatal::from_message)?;
            self.vars.insert(k.clone(), v);
        }
        let met = self.run_workflow(term);
        self.vars = saved;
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

    /// The evaluator named `name`: one given with [`Relentless::evaluators`], else the project's file of that name.
    fn named_evaluator(&self, name: &str) -> Result<Evaluator, Fatal> {
        if let Some(e) = self.named.evaluators.get(name) {
            return Ok(e.clone());
        }
        // an evaluator file named by its absolute path (a module's, rebased to its folder), named after its stem
        let path = std::path::Path::new(name);
        if path.is_absolute() && path.is_file() {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
            return Ok(match crate::core::evaluators::kind_for(path) {
                crate::core::model::EvaluatorKind::Llm { path, .. } => Evaluator::rubric(stem, path),
                _ => Evaluator::script(stem, path),
            });
        }
        let base = crate::paths::config_base(&self.dir);
        match crate::core::evaluators::resolve(name, &base, &self.dir).map_err(Fatal::Other)? {
            crate::core::model::EvaluatorKind::Llm { path, .. } => Ok(Evaluator::rubric(name, path)),
            crate::core::model::EvaluatorKind::Script { path } => Ok(Evaluator::script(name, path)),
            _ => Err(Fatal::from_message(format!("evaluator `{name}`: a file is a script or a rubric"))),
        }
    }
}

/// One lane of a `par`: the term on its fork, then the fork's attempt, so the merge takes what it kept.
fn lane(fork: &mut Relentless, w: &Workflow) -> Result<bool, Fatal> {
    let met = fork.run_workflow(w)?;
    fork.settle()?;
    Ok(met)
}
