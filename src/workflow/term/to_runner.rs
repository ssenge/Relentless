//! Lowering onto the runner: a term of the process shape — a `seq` of phases (`seq` with an `id` and a `name`),
//! each a `seq` of atoms, `when`s around atoms, `each`es, `par`s and `choice`s of tries — becomes the runner's phases
//! of atoms. Anything else of the file the runner can't run is a located "not interpretable yet" problem.

use std::collections::BTreeMap;

use super::atoms::{AgentAtom, ConditionAtom, Contract, ExamAtom, GateAtom, Invariant, ScriptAtom, SkipAtom};
use super::file::{AtomDefaults, WorkflowFile};
use super::import::Import;
use super::node::{SeqHead, Workflow};
use super::{foreign, not_yet, ENGINE_PROCESS};
use crate::problem::Problem;
use crate::workflow::runner::format::{Check, DeclaredCheck, Kind, ChoiceSpec, OneOrMany, Phase, Program, ProcessEvaluator,
                                       ProcessMemory, ProcessSettings, Node};
use crate::workflow::runner::choice::{AgentTry, TrySpec};
use crate::workflow::runner::settings::AtomSettings;

/// The runner's phases for `f`, or every problem found.
pub fn lower(f: &WorkflowFile) -> Result<Program, Vec<Problem>> {
    let mut p = vec![];
    foreign(&mut p, ENGINE_PROCESS, &loop_keys(f));
    undirected(&mut p, "invariant", &f.invariant);
    let mut l = Lower { f, p: vec![], vars: f.vars.clone() };
    let phases = l.phases();
    p.append(&mut l.p);
    let vars = l.vars;
    let s = f.settings.clone().unwrap_or_default();
    let process = Program {
        vars,
        vars_file: f.vars_file.clone(),
        roles: f.roles.clone(),
        dirs: f.dirs.clone().unwrap_or_default(),
        settings: ProcessSettings { project: s.project, extra_keys: s.extra_keys, defaults: defaults(&f.defaults, &mut p), skip: s.skip,
                                    quality: s.quality, models: s.models },
        memory: ProcessMemory { enabled: f.memory.as_ref().is_some_and(|m| m.enabled) },
        user_settings: f.user_settings,
        user_env: f.user_env.clone().unwrap_or_default(),
        preflight: f.preflight.unwrap_or(true),
        on_regression: if f.invariant.no_regression == Some(true) { "rollback" } else { "annotate" }.into(),
        evaluator: ProcessEvaluator { timeout: f.evaluator.timeout.unwrap_or(ProcessEvaluator::default().timeout) },
        min_free_disk: f.min_free_disk,
        agents: f.agents.clone(),
        run: f.run.clone().unwrap_or_default(),
        deny: f.deny.clone(),
        evaluators: f.evaluators.clone(),
        repair: f.repair.clone(),
        choice: f.tools.as_ref().map(|t| ChoiceSpec { tool_run: t.run.clone(), tool_commits: t.commits.clone(), tools: t.available.clone() }),
        ui: f.ui.clone(),
        phases,
    };
    if p.is_empty() {
        Ok(process)
    } else {
        Err(p)
    }
}

/// A problem at each ratchet of `inv` without a `direction`: the runner has no evaluator to imply one.
fn undirected(p: &mut Vec<Problem>, at: &str, inv: &Invariant) {
    for name in inv.ratchet.iter().filter(|(_, r)| r.direction.is_none()).map(|(n, _)| n) {
        p.push(Problem::new(format!("{at}.ratchet.{name}"), "a ratchet on the runner says its `direction` (`up` or `down`)"));
    }
}

/// The keys of the loop engine `f` sets, each with whether it does.
fn loop_keys(f: &WorkflowFile) -> Vec<(&'static str, bool)> {
    vec![("abort_if", f.abort_if.is_some()), ("notify_if", f.notify_if.is_some()), ("notify", f.notify.is_some()),
         ("limits", f.limits.is_some()), ("groups", !f.groups.is_empty()), ("oscillation_window", f.oscillation_window.is_some()),
         ("merge_requires_improvement", f.merge_requires_improvement), ("heartbeat_secs", f.heartbeat_secs.is_some()),
         ("watchdog", f.watchdog.is_some()), ("ratelimit_backoff_secs", f.ratelimit_backoff_secs.is_some()),
         ("ratelimit_min_gap_secs", f.ratelimit_min_gap_secs.is_some()), ("hooks", f.hooks.is_some()),
         ("prompt_includes", !f.prompt_includes.is_empty()), ("summary", f.summary.is_some()),
         ("session_isolation", f.session_isolation.is_some()), ("instructions", f.instructions.is_some()),
         ("context", !f.context.is_empty()), ("isolation_policy", f.isolation_policy.is_some()),
         ("evaluator.evidence_max_mb", f.evaluator.evidence_max_mb.is_some()), ("evaluator.image", f.evaluator.image.is_some())]
}

/// Every atom's settings unless its own say otherwise.
fn defaults(d: &AtomDefaults, p: &mut Vec<Problem>) -> AtomSettings {
    foreign(p, ENGINE_PROCESS, &[("defaults.worker_args", d.worker_args.is_some()), ("defaults.state", d.state.is_some()),
                                 ("defaults.role_prompt", d.role_prompt.is_some()),
                                 ("defaults.isolation", d.isolation.is_some()), ("defaults.image", d.image.is_some())]);
    AtomSettings { worker: d.worker.clone(), critic: d.critic.clone(), repairs: d.max, inputs: d.reads.clone(), outputs: d.writes.clone(),
                   tools: d.tools.clone(), first: d.first.clone(), choice: None, note: d.note.clone(), retry: d.retry.clone(),
                   timeout: d.timeout }
}

/// The walk over the term, with the problems it finds and the run's variables (the file's, and what imports bind).
struct Lower<'a> {
    f: &'a WorkflowFile,
    p: Vec<Problem>,
    vars: BTreeMap<String, String>,
}

impl Lower<'_> {
    /// The phases: the items of the top-level `seq`, each a `seq` with an id.
    fn phases(&mut self) -> Vec<Phase> {
        let Some(Workflow::Seq { items, .. }) = &self.f.workflow else {
            let why = "the runner takes a `seq` of phases (each a `seq` with an `id` and a `name`)";
            self.p.push(not_yet("workflow", why));
            return vec![];
        };
        let mut out = vec![];
        for (i, item) in items.iter().enumerate() {
            let at = format!("workflow.seq[{i}]");
            let (at, item) = match item {
                Workflow::Import(imp) => match self.imported(&at, imp) {
                    Some(t) => (format!("{at}.import"), t),
                    None => continue,
                },
                _ => (at, item),
            };
            match item {
                Workflow::Seq { head, items } if head.id.is_some() => out.push(self.phase(&at, head, items)),
                _ => self.p.push(not_yet(&at, "a phase is a `seq` with an `id` and a `name`")),
            }
        }
        out
    }

    fn phase(&mut self, at: &str, head: &SeqHead, items: &[Workflow]) -> Phase {
        let id = head.id.clone().unwrap_or_default();
        Phase { name: head.name.clone().unwrap_or_else(|| id.clone()), id, before: head.before.clone(), after: head.after.clone(),
                meta: head.meta.clone(), nodes: self.nodes(at, "seq", items) }
    }

    /// The atoms of a list of terms at `at.<key>[i]`; an import of a `seq` (not a phase) gives its atoms in its place.
    fn nodes(&mut self, at: &str, key: &str, items: &[Workflow]) -> Vec<Node> {
        let mut out = vec![];
        for (i, t) in items.iter().enumerate() {
            let here = format!("{at}.{key}[{i}]");
            match t {
                Workflow::Import(imp) if matches!(imp.resolved.as_deref(), Some(Workflow::Seq { head, .. }) if head.id.is_none()) => {
                    if let Some(Workflow::Seq { items, .. }) = self.imported(&here, imp) {
                        out.extend(self.nodes(&format!("{here}.import"), "seq", items));
                    }
                }
                _ => out.extend(self.node(&here, t)),
            }
        }
        out
    }

    /// The term `imp` at `at` stands for, its `with:` added to the run's variables; none (a problem) when it was not
    /// resolved. A slot left on it (its export is no atom) and a variable bound to two values are not interpretable yet.
    fn imported<'w>(&mut self, at: &str, imp: &'w Import) -> Option<&'w Workflow> {
        let Some(t) = imp.resolved.as_deref() else {
            self.p.push(not_yet(&format!("{at}.import"), "an unresolved `import` (its modules are read from the workflow file's folder)"));
            return None;
        };
        if !imp.slots.is_empty() {
            self.p.push(not_yet(&format!("{at}.slots.postcondition"), "a `postcondition` slot of an export that is no atom on the runner"));
        }
        for (k, v) in &imp.with {
            match self.vars.get(k) {
                Some(old) if old != v => self.p.push(not_yet(&format!("{at}.with.{k}"),
                    &format!("`{k}` is `{v}` here and `{old}` elsewhere: the runner has one value per variable for the whole run"))),
                _ => drop(self.vars.insert(k.clone(), v.clone())),
            }
        }
        Some(t)
    }

    /// One term in an atom's place.
    fn node(&mut self, at: &str, t: &Workflow) -> Option<Node> {
        match t {
            Workflow::Ref(name) => self.named(at, name),
            Workflow::Agent(a) => self.agent(&format!("{at}.agent"), a),
            Workflow::Script(s) => Some(self.script(&format!("{at}.script"), s)),
            Workflow::Gate(g) => Some(self.gate(&format!("{at}.gate"), g)),
            Workflow::Condition(c) => Some(self.condition(&format!("{at}.condition"), c)),
            Workflow::Exam(e) => Some(self.exam(&format!("{at}.exam"), e)),
            Workflow::Skip(s) => Some(self.skip(&format!("{at}.skip"), s)),
            Workflow::When { condition, body, otherwise } => self.when(at, condition, body, otherwise.is_some()),
            Workflow::Choice { items, until } => self.choice(at, items, until.is_some()),
            Workflow::Each { id, name, lanes, items_source, body } => {
                let mut s = self.container(at, id, name, Kind::Each)?;
                (s.items, s.parallel) = (Some(items_source.clone()), lanes.clone());
                s.nodes = match body.as_ref() {
                    Workflow::Seq { head, items } if head.id.is_none() => self.nodes(&format!("{at}.do"), "seq", items),
                    one => self.node(&format!("{at}.do"), one).into_iter().collect(),
                };
                Some(s)
            }
            Workflow::Par { id, name, lanes, items } => {
                let mut s = self.container(at, id, name, Kind::Par)?;
                s.parallel = lanes.clone();
                s.nodes = self.nodes(at, "par", items);
                Some(s)
            }
            Workflow::Seq { .. } => self.none(at, "a `seq` inside a phase (list its atoms in the phase, or make it an `each` or a `par`)"),
            Workflow::Until { .. } => self.none(at, "`until` on the runner (an atom's `max` repeats it until its postcondition holds)"),
            Workflow::Attempt { .. } => self.none(at, "`attempt` on the runner"),
            Workflow::Import(imp) => {
                let t = self.imported(at, imp)?;
                self.node(&format!("{at}.import"), t)
            }
        }
    }

    /// No atom: the term is not interpretable yet.
    fn none(&mut self, at: &str, why: &str) -> Option<Node> {
        self.p.push(not_yet(at, why));
        None
    }

    /// An `each`'s or `par`'s atom, which needs an id.
    fn container(&mut self, at: &str, id: &Option<String>, name: &Option<String>, kind: Kind) -> Option<Node> {
        let Some(id) = id.clone() else { return self.none(&format!("{at}.id"), "an `each` or a `par` of a process needs an `id`") };
        Some(Node { name: name.clone().unwrap_or_else(|| id.clone()), id, kind, ..Node::default() })
    }

    /// An atom named under `atoms:`, as the agent atom whose id is the name.
    fn named(&mut self, at: &str, name: &str) -> Option<Node> {
        let Some(a) = self.f.atoms.get(name) else {
            let known: Vec<&str> = self.f.atoms.keys().map(String::as_str).collect();
            self.p.push(Problem::new(at, format!("no atom `{name}` under `atoms:` (there: {})", known.join(", "))));
            return None;
        };
        if a.id.as_deref().is_some_and(|id| id != name) {
            return self.none(&format!("atoms.{name}.id"), "a named atom's id is its name");
        }
        let a = AgentAtom { id: Some(name.to_string()), ..a.clone() };
        self.agent(&format!("atoms.{name}"), &a)
    }

    /// The atom of an atom: its id and name, kind, contract and the keys every kind shares.
    fn base(&mut self, at: &str, id: &Option<String>, name: &Option<String>, kind: Kind, c: Contract) -> Node {
        if id.is_none() {
            self.p.push(Problem::new(format!("{at}.id"), "an atom of a process needs an `id`"));
        }
        let id = id.clone().unwrap_or_default();
        let invariant = self.invariant(at, c.invariant);
        let settings = AtomSettings { inputs: c.reads, outputs: c.writes, ..AtomSettings::default() };
        Node { name: name.clone().unwrap_or_else(|| id.clone()), id, kind, checks: self.checks(c.postcondition),
               precondition: c.precondition.into_iter().map(|c| c.0).collect(), invariant,
               settings: (settings != AtomSettings::default()).then_some(settings), ..Node::default() }
    }

    /// The run's invariant with the atom's own added: its conditions, ratchets and protected paths. The regression rule is
    /// the run's alone on the runner; a ratchet says its direction.
    fn invariant(&mut self, at: &str, own: Option<Invariant>) -> Invariant {
        let mut inv = self.f.invariant.clone();
        inv.no_regression = None;
        if let Some(own) = own {
            if own.no_regression.is_some() {
                self.p.push(not_yet(&format!("{at}.invariant.no_regression"), "an atom's own regression rule on the runner (it is the run's `invariant.no_regression`)"));
            }
            undirected(&mut self.p, &format!("{at}.invariant"), &own);
            inv.conditions.extend(own.conditions.into_iter().filter(|c| !self.f.invariant.conditions.contains(c)));
            inv.ratchet.extend(own.ratchet);
            inv.protected = crate::protect::union(&inv.protected, &own.protected);
        }
        inv
    }

    /// A postcondition as the runner's checks: a string naming a declared evaluator is that evaluator.
    fn checks(&self, post: Vec<Check>) -> Vec<Check> {
        post.into_iter()
            .map(|c| match c {
                Check::Command(n) if self.f.evaluators.contains_key(&n) => {
                    Check::Declared(DeclaredCheck { evaluator: n, when: None, observe: false, yield_after: None, inline: None })
                }
                other => other,
            })
            .collect()
    }

    fn agent(&mut self, at: &str, a: &AgentAtom) -> Option<Node> {
        const NOT: [&str; 9] = ["role", "role_prompt", "worker_args", "state", "stage_only", "isolation",
                                 "image", "readonly", "writable"];
        let keys: Vec<(String, bool)> = a.keys().into_iter().map(|k| (format!("{at}.{k}"), NOT.contains(&k))).collect();
        foreign(&mut self.p, ENGINE_PROCESS, &keys);
        let mut s = self.base(at, &a.id, &a.name, Kind::Agent, a.contract());
        let mut set = s.settings.take().unwrap_or_default();
        (set.worker, set.critic, set.tools, set.first, set.note, set.retry, set.timeout) =
            (a.worker.clone(), a.critic.clone(), a.tools.clone(), a.first.clone(), a.note.clone(), a.retry.clone(), a.timeout);
        s.settings = (set != AtomSettings::default()).then_some(set);
        (s.prompt, s.review, s.repairs, s.sections, s.quality, s.on_fail) =
            (self.prompt_file(at, &a.prompt), a.review.clone(), a.max, a.sections.clone(), a.quality, a.on_fail.clone());
        (s.constraints, s.deny, s.before, s.after, s.meta) = (a.constraints.clone(), a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
        Some(s)
    }

    /// An agent atom's prompt as the runner takes it: a file; a prompt's text is not interpretable yet.
    fn prompt_file(&mut self, at: &str, prompt: &Option<String>) -> Option<String> {
        let (text, file) = crate::core::prompts::split(prompt);
        if text.is_some() {
            self.p.push(not_yet(&format!("{at}.prompt"), "a prompt's text on the runner (it takes a prompt file: one word ending in `.md`)"));
        }
        file
    }

    fn script(&mut self, at: &str, a: &ScriptAtom) -> Node {
        let mut s = self.base(at, &a.id, &a.name, Kind::Script, a.contract());
        (s.run, s.constraints, s.deny, s.before, s.after, s.meta) =
            (a.run.clone(), a.constraints.clone(), a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
        s
    }

    fn gate(&mut self, at: &str, a: &GateAtom) -> Node {
        let mut s = self.base(at, &a.id, &a.name, Kind::Gate, a.contract());
        (s.question, s.doc, s.prepare, s.owner, s.go_live) = (a.question.clone(), a.doc.clone(), a.prepare.clone(), a.owner.clone(), a.go_live);
        (s.deny, s.before, s.after, s.meta) = (a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
        s
    }

    fn condition(&mut self, at: &str, a: &ConditionAtom) -> Node {
        let mut s = self.base(at, &a.id, &a.name, Kind::Condition, a.contract());
        (s.before, s.after, s.meta) = (a.before.clone(), a.after.clone(), a.meta.clone());
        s
    }

    fn exam(&mut self, at: &str, a: &ExamAtom) -> Node {
        let mut s = self.base(at, &a.id, &a.name, Kind::Exam, a.contract());
        let mut set = s.settings.take().unwrap_or_default();
        (set.worker, set.critic, set.retry, set.timeout) = (a.worker.clone(), a.critic.clone(), a.retry.clone(), a.timeout);
        s.settings = (set != AtomSettings::default()).then_some(set);
        (s.examinee, s.answers, s.grader, s.repairer, s.rounds) =
            (a.examinee.clone(), a.answers.clone(), a.grader.clone(), a.repairer.clone(), a.rounds);
        (s.fresh, s.findings_ids, s.dispute, s.repairs) = (a.fresh.clone(), a.findings_ids.clone(), a.dispute.clone(), a.max);
        (s.constraints, s.deny, s.before, s.after, s.meta) = (a.constraints.clone(), a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
        s
    }

    fn skip(&mut self, at: &str, a: &SkipAtom) -> Node {
        let mut s = self.base(at, &a.id, &a.name, Kind::Skip, Contract::default());
        s.meta = a.meta.clone();
        s
    }

    /// `when` around an atom: the atom runs when the conditions (commands, met on exit 0) hold.
    fn when(&mut self, at: &str, condition: &super::node::Conditions, body: &Workflow, otherwise: bool) -> Option<Node> {
        if otherwise {
            return self.none(&format!("{at}.otherwise"), "`otherwise` on the runner");
        }
        let mut s = self.node(&format!("{at}.do"), body)?;
        if s.when.is_some() {
            return self.none(&format!("{at}.do"), "a `when` in a `when` (list both conditions in one)");
        }
        let all = condition.all();
        s.when = Some(if all.len() == 1 { OneOrMany::One(all[0].clone()) } else { OneOrMany::Many(all) });
        Some(s)
    }

    /// A `choice` of tries of one agent atom: the atom and its tries, first to last. The first try is the atom; each
    /// later one names the same `id` and sets only its `worker` and `max`.
    fn choice(&mut self, at: &str, items: &[Workflow], until: bool) -> Option<Node> {
        if until {
            return self.none(&format!("{at}.until"), "a `choice`'s own `until` (each try ends when the atom's postcondition holds)");
        }
        let tries: Vec<&AgentAtom> = items.iter().filter_map(|t| if let Workflow::Agent(a) = t { Some(a.as_ref()) } else { None }).collect();
        if tries.is_empty() || tries.len() != items.len() {
            return self.none(at, "a `choice` on the runner is tries of one agent atom (`agent:` items)");
        }
        let mut s = self.agent(&format!("{at}.choice[0].agent"), tries[0])?;
        let mut specs = vec![TrySpec::Agent(AgentTry::default())];
        for (i, t) in tries.iter().enumerate().skip(1) {
            let here = format!("{at}.choice[{i}].agent");
            if t.id != tries[0].id {
                self.p.push(Problem::new(format!("{here}.id"), "every try of a `choice` names the first one's `id`"));
            }
            let extra: Vec<(String, bool)> =
                t.keys().into_iter().map(|k| (format!("{here}.{k}"), !["id", "worker", "max"].contains(&k))).collect();
            if let Some((k, _)) = extra.iter().find(|(_, on)| *on) {
                self.p.push(not_yet(k, "a later try of a `choice` sets only its `worker` and `max`"));
            }
            let w = t.worker.clone().unwrap_or_default();
            specs.push(TrySpec::Agent(AgentTry { model: w.model, effort: w.effort, agent: w.agent, repairs: t.max, ..AgentTry::default() }));
        }
        let mut set = s.settings.take().unwrap_or_default();
        set.choice = Some(specs);
        s.settings = Some(set);
        Some(s)
    }
}
