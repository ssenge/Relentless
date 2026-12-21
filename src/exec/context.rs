//! The executor's run ([`Exec`], A-37): rlt's flow plus how the workflow's atoms run: its settings, hooks around atoms
//! and phases, the evaluator cache, the processes atoms leave running, and the registries the flow's callbacks need (a
//! step's key, its phase). What the term's walk ([`super::term`]) and the atom kinds work through.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Deref;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::format::WorkflowSpec;
use super::hooks::{self, Scope, When};
use super::number::Numbered;
use super::settings::Settings;
use super::{bases, leftovers};
use crate::core::model::{Evaluator, EvaluatorKind};
use crate::driver::{Relentless, Fatal, Atom};
use crate::workflow::{Flow, Roles, Run};

/// What the flow's callbacks share with the run: they outlive the call that registered them, so they hold it by `Rc`.
pub struct Shared {
    pub spec: WorkflowSpec,
    pub home: PathBuf,
    pub project: PathBuf,
    pub vars: BTreeMap<String, String>,
    /// the atom settings, for the hooks that read what an atom declares
    pub settings: Settings,
    pub hooks: hooks::File,
    /// label → key, for the atoms the callbacks are told by label
    pub keys: RefCell<HashMap<String, String>>,
    /// key → the atom's id (an `each` instance → its child's id)
    pub ids: RefCell<HashMap<String, String>>,
    /// key → its phase's id
    pub phases: RefCell<HashMap<String, String>>,
    /// key → what the repair's brief says the failed atom keeps to
    pub constraints: RefCell<HashMap<String, String>>,
    /// key → what the checks after the atom hold it to ([`super::contract`])
    pub contracts: RefCell<HashMap<String, super::contract::Registered>>,
    /// the invariant evaluators' evaluations at the start of each atom ([`super::contract`])
    pub started: super::contract::Started,
    /// the phase the run is in
    pub phase: RefCell<Option<String>>,
    /// the evaluators the run declares, by name: what a condition of an atom's contract names first
    pub named: BTreeMap<String, Evaluator>,
    /// what this run's atoms leave running (`run.leftovers`)
    pub watch: Option<leftovers::Watch>,
}

/// What a run needs besides rlt itself.
pub struct Init {
    pub spec: WorkflowSpec,
    pub list: Vec<Numbered>,
    pub home: PathBuf,
    pub settings: Settings,
    pub vars: BTreeMap<String, String>,
    pub roles: Option<Roles>,
    pub force: Option<Atom>,
}

/// A run of a workflow: rlt's flow, the workflow's settings and the registries.
pub struct Exec {
    flow: Flow,
    pub shared: Rc<Shared>,
    pub project: PathBuf,
    pub home: PathBuf,
    /// the atoms numbered: the workflow's, and a Rust term's as it first runs one
    pub list: RefCell<Vec<Numbered>>,
    pub settings: Settings,
    pub roles: Option<Roles>,
    /// the variables of the term running now: an import's `with:`, an `each`'s item
    pub scoped: RefCell<BTreeMap<String, String>>,
    /// why the last part of the term that ended unmet did: what a run that ends unmet says
    pub unmet: RefCell<Option<String>>,
    /// how many atoms have run: an `until` whose body ran none can never come to hold
    pub ran: std::cell::Cell<u64>,
}

impl Deref for Exec {
    type Target = Flow;
    fn deref(&self) -> &Flow {
        &self.flow
    }
}

impl Exec {
    /// The run on `rlt`, starting and ending as `run` says, with the workflow's callbacks and its repair.
    pub fn new(rlt: impl Into<Arc<Relentless>>, run: Run, init: Init) -> Exec {
        Exec::build(rlt, run, init, None)
    }

    /// The run a term built in Rust runs on (`Workflow::run`): `rlt`, with every setting at its default, the roles it
    /// was given (else the agents installed here), its workflow's folder its home. An unmet atom at its top is the
    /// caller's to take (`Fatal::Unmet`), as Rust's own control flow does.
    pub fn for_rust(rlt: Arc<Relentless>) -> Exec {
        let vars = rlt.vars_now();
        let (home, roles) = (rlt.base(), rlt.run_roles().ok());
        let init = Init { spec: WorkflowSpec::of_rust(), list: vec![], home, settings: Settings::default(), vars, roles, force: None };
        let p = Exec::build(rlt, Run::default(), init, None);
        p.handled.set(1);
        p
    }

    /// The run this one runs on, shared.
    pub fn relentless(&self) -> Arc<Relentless> {
        self.flow.relentless()
    }

    /// The lanes of a block ran its children: see [`Flow::passed`].
    pub fn passed(&self, children: &[String]) {
        self.flow.passed(children);
    }

    /// Whether the run has come to its `--from`: the lanes it starts begin there.
    pub fn began(&self) -> bool {
        self.flow.began()
    }

    /// One lane of a parallel `each`: the run's engine instance in the lane's worktree. It starts in `phase` (the phase
    /// the run was in at the `each`: its `before` commands ran once, not once per lane), leaves the evaluation cache the lanes
    /// share alone, and ends only the processes its own steps left running; `begun`: the run had come to its `--from`, so the
    /// lane's steps run whatever `--from` names.
    pub fn new_lane(rlt: impl Into<Arc<Relentless>>, run: Run, init: Init, (phase, begun): (Option<String>, bool)) -> Exec {
        let p = Exec::build(rlt, run, init, Some(phase));
        if begun {
            p.flow.begin();
        }
        p
    }

    fn build(rlt: impl Into<Arc<Relentless>>, run: Run, init: Init, lane: Option<Option<String>>) -> Exec {
        let rlt: Arc<Relentless> = rlt.into();
        let project = rlt.dir().to_path_buf();
        let spec = &init.spec;
        if lane.is_none() {
            let _ = std::fs::remove_dir_all(crate::git::common_dir(&project).join("rlt-evaluations"));
        }
        let roots = if lane.is_some() { leftovers::Roots::Spawned } else { leftovers::Roots::Process };
        let watch = spec.run.leftovers.then(|| {
            let (watch, ended) = leftovers::watch(&project, roots);
            if ended > 0 {
                rlt.info(&format!("ended {ended} processes that earlier, stopped runs left running"));
            }
            watch
        });
        let hooks = spec.run.hooks.as_ref().and_then(|h| h.process.as_ref()).map(|f| hooks::read(&init.home.join(f))).unwrap_or_default();
        let shared = Rc::new(Shared { spec: init.spec.clone(), home: init.home.clone(), project: project.clone(),
            vars: init.vars, settings: init.settings.clone(), hooks, keys: RefCell::default(), ids: RefCell::default(), phases: RefCell::default(),
            constraints: RefCell::default(), contracts: RefCell::default(), started: Default::default(), phase: RefCell::new(lane.flatten()), watch,
            named: rlt.declared_evaluators() });
        let mut flow = Flow::new(rlt, run);
        if let Some(h) = &spec.run.history {
            flow = flow.history(h);
        }
        flow = flow.own(spec.run.own.clone());
        if let (Some(tf), Some(force)) = (&spec.repair, init.force) {
            flow = flow.on_failure(force, tf.max);
        }
        let s5 = Rc::clone(&shared);
        if spec.repair.as_ref().is_some_and(|tf| !tf.checks.is_empty()) {
            flow = flow.fix_checks(move |f, name, base| super::commands::fix_evaluators(&s5, f, name, base));
        }
        let order: Vec<String> = init.list.iter().filter(|s| s.number.is_some()).map(|s| s.id.clone()).collect();
        flow = flow.order(order);
        let auto = init.settings.auto_approved("repair", "", false);
        let (s1, s2, s3, s4) = (Rc::clone(&shared), Rc::clone(&shared), Rc::clone(&shared), Rc::clone(&shared));
        let flow = flow
            .constraints(move |f, name| s1.constraints.borrow().get(&f.key_of(name)).cloned())
            .trust(move |failed, at| auto || trusted(&s2, failed, at))
            .hooks(move |f, name, when| atom_hooks(&s3, f, name, when))
            .on_start(move |f, name| starting(&s4, f, name));
        Exec { flow, shared, project, home: init.home, list: RefCell::new(init.list), settings: init.settings, roles: init.roles,
               scoped: RefCell::default(), unmet: RefCell::default(), ran: Default::default() }
    }

    /// The check run through the evaluation cache (`rlt cached`): the worker's self-check and the run's evaluator run it on
    /// the same content, and the second one is answered from the first.
    pub fn cached(&self, check: &Evaluator) -> Result<Evaluator, Fatal> {
        let EvaluatorKind::Script { path } = &check.kind else { return Ok(check.clone()) };
        let Some(cache) = &self.shared.spec.run.evaluator_cache else { return Ok(check.clone()) };
        let rlt = std::env::current_exe().map_err(|e| anyhow::anyhow!("finding rlt: {e}"))?;
        let ignore: String = cache.ignore.iter().map(|i| format!(" --ignore {}", super::commands::quote(i))).collect();
        let wrapper = self.wrapper(&format!("{}-cached.sh", check.name),
            &format!("{} cached{ignore} -- {}", super::commands::quote(&rlt.display().to_string()), path.display()))?;
        // the wrapper stands in for the check, so the check's own marks (observe, yield, inline, its time limit) go with it
        let mut cached = Evaluator::script(check.name.clone(), wrapper.as_str());
        (cached.observe, cached.inline, cached.timeout) = (check.observe, check.inline, check.timeout);
        cached.yield_after = check.yield_after.clone();
        Ok(cached)
    }

    /// A lane's end: what its last atom left running ends and its history is written. The phase's after-hooks are the
    /// run's, once the lanes are joined.
    pub fn finish_lane(&self) -> Result<(), Fatal> {
        reaped(&self.flow, &self.shared, "the lane's end");
        self.flush()
    }

    /// The phase the run is in, which a lane starts in.
    pub fn phase_now(&self) -> Option<String> {
        self.shared.phase.borrow().clone()
    }

    /// The run's end: what the last atom left running ends, and the last phase's after-hooks and commands run.
    pub fn finish(&self) -> Result<(), Fatal> {
        reaped(&self.flow, &self.shared, "the run's end");
        let Some(phase) = self.shared.phase.borrow().clone() else { return self.flush() };
        let checked = leaving(&self.shared, &self.flow, "the run's end", &phase);
        self.flush()?;
        match checked {
            Ok(()) => Ok(()),
            Err(why) => self.fail("the run's end", &why),
        }
    }
}

/// Whether the repair's proposal goes ahead without a human: a rule of `repair.trust` matches the failed atom
/// (by its label) and the atom to re-enter.
fn trusted(shared: &Shared, failed: &str, at: &str) -> bool {
    let key = shared.keys.borrow().get(failed).cloned().unwrap_or_default();
    let id = shared.ids.borrow().get(&key).cloned().unwrap_or_default();
    let phase = shared.phases.borrow().get(&key).cloned().unwrap_or_default();
    shared.spec.repair.iter().flat_map(|tf| &tf.trust).any(|t| {
        t.reenter == at && (t.failed_in == phase || t.failed_in == id) && !t.except.contains(&id)
    })
}

/// The hooks around atom `name`.
fn atom_hooks(shared: &Shared, f: &Flow, name: &str, when: crate::workflow::When) -> Vec<Evaluator> {
    let when = if when == crate::workflow::When::Before { When::Before } else { When::After };
    let key = f.key_of(name);
    let id = shared.ids.borrow().get(&key).cloned().unwrap_or_else(|| key.clone());
    let scope = Scope::Node { key: &key, id: &id };
    let commands = hook_commands(shared, &scope, when);
    let mut evaluators = hooks::evaluators(f, &commands, &scope, when, &|n| declared_evaluator(shared, n));
    evaluators.extend(super::builtin::evaluators(shared, &key, &id, when));
    evaluators.extend(super::contract::evaluators(shared, &key, when));
    evaluators
}

/// The declared evaluator of the workflow file a hooks entry names.
fn declared_evaluator(shared: &Shared, name: &str) -> Option<Evaluator> {
    super::declared::evaluator(shared, name).ok()
}

/// The hook commands of `scope`: the workflow's file's, then the project's.
fn hook_commands(shared: &Shared, scope: &Scope, when: When) -> Vec<String> {
    let project = shared.spec.run.hooks.as_ref().and_then(|h| h.project.as_ref())
        .map(|p| hooks::read(&shared.project.join(p))).unwrap_or_default();
    hooks::commands((&shared.hooks, &shared.home), (&project, &shared.project), scope, when)
}

/// An atom starts: what the atom before it left running ends, its base is marked (the first start keeps it); when it
/// starts another phase, the last phase's after-hooks and commands and this one's before-hooks and commands run.
fn starting(shared: &Shared, flow: &Flow, name: &str) -> Result<(), String> {
    reaped(flow, shared, name);
    let key = flow.key_of(name);
    bases::mark(&shared.project, &key);
    let Some(now) = shared.phases.borrow().get(&key).cloned() else { return Ok(()) };
    let previous = shared.phase.replace(Some(now.clone()));
    if previous.as_deref() == Some(now.as_str()) {
        return Ok(());
    }
    if let Some(p) = &previous {
        leaving(shared, flow, name, p)?;
    }
    for c in phase_of(shared, &now).map(|p| p.before.clone()).unwrap_or_default() {
        super::commands::run_plain(shared, &c, &now)?;
    }
    let commands = hook_commands(shared, &Scope::Phase(&now), When::Before);
    hooks::check(flow, name, &commands, &Scope::Phase(&now), When::Before, &|n| declared_evaluator(shared, n))
}

/// The phase `id` leaves: its after-hooks and its `after` commands.
fn leaving(shared: &Shared, flow: &Flow, name: &str, id: &str) -> Result<(), String> {
    let commands = hook_commands(shared, &Scope::Phase(id), When::After);
    hooks::check(flow, name, &commands, &Scope::Phase(id), When::After, &|n| declared_evaluator(shared, n))?;
    for c in phase_of(shared, id).map(|p| p.after.clone()).unwrap_or_default() {
        super::commands::run_plain(shared, &c, id)?;
    }
    Ok(())
}

fn phase_of<'a>(shared: &'a Shared, id: &str) -> Option<&'a super::format::Phase> {
    shared.spec.phases.iter().find(|p| p.id == id)
}

/// Ends what the atom before `name` left running, and says so.
fn reaped(flow: &Flow, shared: &Shared, name: &str) {
    if !shared.spec.run.leftovers {
        return;
    }
    let ended = shared.watch.as_ref().map_or(0, leftovers::Watch::reap);
    if ended > 0 {
        flow.info(&format!("ended {ended} processes the atom before {name} left running"));
    }
}
