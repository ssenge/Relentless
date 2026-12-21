//! The listing of a workflow: its run-level settings ([`WorkflowSpec`]) and its atoms in order, grouped in phases (a `seq` with
//! an `id`; the atoms outside one are in the phase `workflow`), each atom as the [`Node`] the executor runs it with. Every
//! term has one, whatever its shape: it is what the numbers (`1.2`, `G1`), `rlt show`, `rlt check` and the reports read.
//! The executor walks the term itself ([`super::term`]) and takes an atom's node from [`node`], the same function.

use std::collections::BTreeMap;

use crate::exec::choice::{AgentTry, TrySpec};
use crate::exec::format::{Check, ChoiceSpec, DeclaredCheck, Kind, Node, OneOrMany, Phase, ProcessEvaluator, ProcessMemory, ProcessSettings, WorkflowSpec};
use crate::exec::settings::AtomSettings;
use crate::workflow::term::atoms::{ConditionAtom, Contract, ExamAtom, GateAtom, Invariant, ScriptAtom, SkipAtom, TaskAtom};
use crate::workflow::term::file::{AtomDefaults, WorkflowFile};
use crate::workflow::term::node::{SeqHead, Workflow};

/// The phase of the atoms no `seq` with an `id` holds.
pub const WORKFLOW: &str = "workflow";

/// The run-level settings of `f` and the listing of its term.
pub fn program(f: &WorkflowFile) -> WorkflowSpec {
    let s = f.settings.clone().unwrap_or_default();
    let mut spec = WorkflowSpec {
        vars: f.vars.clone(),
        vars_file: f.vars_file.clone(),
        roles: f.roles.clone(),
        dirs: f.dirs.clone().unwrap_or_default(),
        settings: ProcessSettings { project: s.project, extra_keys: s.extra_keys, defaults: defaults(&f.defaults), skip: s.skip,
                                    quality: s.quality, models: s.models },
        memory: ProcessMemory { enabled: f.memory.as_ref().is_none_or(|m| m.enabled) },
        user_settings: f.user_settings,
        user_env: f.user_env.clone().unwrap_or_default(),
        preflight: f.preflight.unwrap_or(false),
        on_regression: if f.invariant.no_regression == Some(false) { "annotate" } else { "rollback" }.into(),
        evaluator: ProcessEvaluator { timeout: f.evaluator.timeout.unwrap_or(ProcessEvaluator::default().timeout) },
        min_free_disk: f.min_free_disk,
        agents: f.agents.clone(),
        run: f.run.clone().unwrap_or_default(),
        deny: f.deny.clone(),
        evaluators: f.evaluators.clone(),
        repair: f.repair.clone(),
        choice: f.tools.as_ref().map(|t| ChoiceSpec { tool_run: t.run.clone(), tool_commits: t.commits.clone(), tools: t.available.clone() }),
        ui: f.ui.clone(),
        invariant: f.invariant.clone(),
        atoms: f.atoms.clone(),
        atom_defaults: f.defaults.clone(),
        phases: vec![],
    };
    if let Some(w) = &f.workflow {
        let mut l = List { spec: &spec, phases: vec![], open: vec![], vars: BTreeMap::new() };
        l.term(w);
        let (phases, vars) = (l.phases, l.vars);
        spec.phases = phases;
        for (k, v) in vars {
            spec.vars.entry(k).or_insert(v);
        }
    }
    spec
}

/// Every atom's settings unless its own say otherwise.
fn defaults(d: &AtomDefaults) -> AtomSettings {
    AtomSettings { worker: d.worker.clone(), critic: d.critic.clone(), repairs: d.max, inputs: d.reads.clone(), outputs: d.writes.clone(),
                   tools: d.tools.clone(), first: d.first.clone(), choice: None, note: d.note.clone(), retry: d.retry.clone(),
                   timeout: d.timeout }
}

/// The walk that lists a term: the phases so far, the phases open (innermost last) and the variables imports bind.
struct List<'a> {
    spec: &'a WorkflowSpec,
    phases: Vec<Phase>,
    /// indexes into `phases`, innermost last
    open: Vec<usize>,
    vars: BTreeMap<String, String>,
}

impl List<'_> {
    /// The atoms of `w` added where they stand.
    fn term(&mut self, w: &Workflow) {
        match w {
            Workflow::Seq { head, items } if head.id.is_some() => self.phase(head, items),
            Workflow::Seq { items, .. } | Workflow::Choice { items } if !is_tries(w) => items.iter().for_each(|t| self.term(t)),
            Workflow::Until { body, .. } | Workflow::Attempt { body, .. } => self.term(body),
            Workflow::When { condition, body, otherwise: None } if node(self.spec, body).is_some() => {
                let mut n = node(self.spec, body).expect("an atom");
                let all = condition.all();
                n.when = Some(if all.len() == 1 { OneOrMany::One(all[0].clone()) } else { OneOrMany::Many(all) });
                self.push(n);
            }
            Workflow::When { body, otherwise, .. } => {
                self.term(body);
                if let Some(o) = otherwise {
                    self.term(o);
                }
            }
            Workflow::Import(imp) => {
                for (k, v) in &imp.with {
                    self.vars.entry(k.clone()).or_insert_with(|| v.clone());
                }
                if let Some(t) = &imp.resolved {
                    self.term(t);
                }
            }
            Workflow::Each { .. } | Workflow::Par { .. } => {
                let container = self.container(w);
                self.push(container);
            }
            Workflow::Block(_) | Workflow::Direct(_) => {}
            atom => {
                if let Some(n) = node(self.spec, atom) {
                    self.push(n);
                }
            }
        }
    }

    /// A phase: its atoms in a phase of their own, closed at its end.
    fn phase(&mut self, head: &SeqHead, items: &[Workflow]) {
        let id = head.id.clone().unwrap_or_default();
        self.phases.push(Phase { name: head.name.clone().unwrap_or_else(|| id.clone()), id, before: head.before.clone(),
                                 after: head.after.clone(), meta: head.meta.clone(), nodes: vec![] });
        self.open.push(self.phases.len() - 1);
        items.iter().for_each(|t| self.term(t));
        self.open.pop();
    }

    /// `n` into the innermost open phase, or the phase [`WORKFLOW`].
    fn push(&mut self, n: Node) {
        let at = match self.open.last() {
            Some(i) => *i,
            None => match self.phases.iter().position(|p| p.id == WORKFLOW) {
                Some(i) => i,
                None => {
                    self.phases.push(Phase { id: WORKFLOW.into(), name: WORKFLOW.into(), before: vec![], after: vec![], meta: None, nodes: vec![] });
                    self.phases.len() - 1
                }
            },
        };
        self.phases[at].nodes.push(n);
    }

    /// An `each` or a `par` as a container node, its children the atoms of its body (an `each`) or its items (a `par`).
    fn container(&mut self, w: &Workflow) -> Node {
        let mut inner = List { spec: self.spec, phases: vec![], open: vec![], vars: BTreeMap::new() };
        let (kind, lanes, items) = match w {
            Workflow::Each { lanes, items_source, body, .. } => {
                inner.term(body);
                (Kind::Each, lanes.clone(), Some(items_source.clone()))
            }
            Workflow::Par { lanes, items, .. } => {
                items.iter().for_each(|t| inner.term(t));
                (Kind::Par, lanes.clone(), None)
            }
            _ => unreachable!("a container"),
        };
        for (k, v) in inner.vars {
            self.vars.entry(k).or_insert(v);
        }
        let id = id_of(w);
        Node { name: name_of(w).unwrap_or_else(|| id.clone()), id, kind, items, parallel: lanes,
               nodes: inner.phases.into_iter().flat_map(|p| p.nodes).collect(), ..Node::default() }
    }
}

/// Whether `w` is the tries of one task: a `choice` of tasks that all name the first one's `id`. Each later try sets its
/// `worker` and `max`; the atom climbs them (and the project's settings may add tool tries and a decider).
pub fn is_tries(w: &Workflow) -> bool {
    let Workflow::Choice { items } = w else { return false };
    let ids: Vec<Option<&String>> = items.iter().map(|t| match t {
        Workflow::Task(a) => a.id.as_ref(),
        _ => None,
    }).collect();
    items.len() > 1 && ids.iter().all(|i| i.is_some() && *i == ids[0])
}

/// The id of an atom or a container: its own, else its prompt's or command's stem, else its name or question as a word,
/// else what it is.
pub fn id_of(w: &Workflow) -> String {
    match w {
        Workflow::Ref(name) => return name.clone(),
        Workflow::Choice { items } if is_tries(w) => return id_of(&items[0]),
        _ => {}
    }
    if let Some(id) = explicit_id(w) {
        return id;
    }
    if let Some(id) = crate::exec::term::atom_name(w).filter(|n| is_word(n)) {
        return id;
    }
    let text = match w {
        Workflow::Gate(g) => g.name.clone().or_else(|| g.question.clone()),
        Workflow::Task(a) => a.name.clone().or_else(|| a.prompt.clone()),
        _ => name_of(w),
    };
    let slug = text.map(|t| slug(&t)).unwrap_or_default();
    if slug.is_empty() { crate::algebra::head(w).to_string() } else { slug }
}

/// The id an atom or a container says it has.
fn explicit_id(w: &Workflow) -> Option<String> {
    match w {
        Workflow::Task(a) => a.id.clone(),
        Workflow::Script(a) => a.id.clone(),
        Workflow::Gate(a) => a.id.clone(),
        Workflow::Condition(a) => a.id.clone(),
        Workflow::Exam(a) => a.id.clone(),
        Workflow::Skip(a) => a.id.clone(),
        Workflow::Seq { head, .. } => head.id.clone(),
        Workflow::Par { id, .. } | Workflow::Each { id, .. } => id.clone(),
        _ => None,
    }
}

/// Whether `s` is already an id: lower-case letters, digits and `-`, starting with a letter.
fn is_word(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `text` as an id: its first words, lower case, `-` between them.
fn slug(text: &str) -> String {
    let words: Vec<String> = text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(6)
        .map(str::to_ascii_lowercase).collect();
    let s = words.join("-");
    match s.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => s,
        Some(_) => format!("a-{s}"),
        None => s,
    }
}

/// What the views call an atom or a container: its `name`, else none.
fn name_of(w: &Workflow) -> Option<String> {
    match w {
        Workflow::Task(a) => a.name.clone(),
        Workflow::Script(a) => a.name.clone(),
        Workflow::Gate(a) => a.name.clone(),
        Workflow::Condition(a) => a.name.clone(),
        Workflow::Exam(a) => a.name.clone(),
        Workflow::Skip(a) => a.name.clone(),
        Workflow::Seq { head, .. } => head.name.clone(),
        Workflow::Par { name, .. } | Workflow::Each { name, .. } => name.clone(),
        _ => None,
    }
}

/// The node the executor runs atom `w` with (a task, a script, a gate, a condition, an exam, a skip, an atom's name, or
/// a `choice` of one task's tries); none for anything else.
pub fn node(spec: &WorkflowSpec, w: &Workflow) -> Option<Node> {
    let id = id_of(w);
    let mut n = match w {
        Workflow::Ref(name) => {
            let a = spec.atoms.get(name)?;
            return Some(agent(spec, &id, &TaskAtom { id: Some(name.clone()), ..a.clone() }));
        }
        Workflow::Task(a) => agent(spec, &id, a),
        Workflow::Script(s) => script(spec, &id, s),
        Workflow::Gate(g) => gate(spec, &id, g),
        Workflow::Condition(c) => condition(spec, &id, c),
        Workflow::Exam(e) => exam(spec, &id, e),
        Workflow::Skip(s) => skip(spec, &id, s),
        Workflow::Choice { items } if is_tries(w) => one_tasks_tries(spec, &id, items),
        _ => return None,
    };
    if n.name.is_empty() {
        n.name = id;
    }
    Some(n)
}

/// The node of an atom: its id and name, kind, contract and the keys every kind shares.
fn base(spec: &WorkflowSpec, id: &str, name: &Option<String>, kind: Kind, c: Contract) -> Node {
    let invariant = invariant(spec, c.invariant);
    let settings = AtomSettings { inputs: c.reads, outputs: c.writes, ..AtomSettings::default() };
    Node { name: name.clone().unwrap_or_else(|| id.to_string()), id: id.to_string(), kind, checks: checks(spec, c.postcondition),
           precondition: c.precondition.into_iter().map(|c| c.0).collect(), invariant,
           settings: (settings != AtomSettings::default()).then_some(settings), ..Node::default() }
}

/// The atom's own invariant (the run's is the run's: its engine holds every session to it); its regression rule is the
/// run's.
fn invariant(_spec: &WorkflowSpec, own: Option<Invariant>) -> Invariant {
    let mut inv = own.unwrap_or_default();
    inv.no_regression = None;
    inv
}

/// A postcondition as checks: a string naming a declared evaluator is that evaluator.
fn checks(spec: &WorkflowSpec, post: Vec<Check>) -> Vec<Check> {
    post.into_iter()
        .map(|c| match c {
            Check::Command(n) if spec.evaluators.contains_key(&n) => {
                Check::Declared(DeclaredCheck { evaluator: n, when: None, observe: false, yield_after: None, inline: None })
            }
            other => other,
        })
        .collect()
}

fn agent(spec: &WorkflowSpec, id: &str, a: &TaskAtom) -> Node {
    let mut s = base(spec, id, &a.name, Kind::Agent, a.contract());
    let mut set = s.settings.take().unwrap_or_default();
    (set.worker, set.critic, set.tools, set.first, set.note, set.retry, set.timeout) =
        (a.worker.clone(), a.critic.clone(), a.tools.clone(), a.first.clone(), a.note.clone(), a.retry.clone(), a.timeout);
    s.settings = (set != AtomSettings::default()).then_some(set);
    (s.prompt, s.review, s.repairs, s.sections, s.quality, s.on_fail) =
        (a.prompt.clone(), a.review.clone(), a.max, a.sections.clone(), a.quality, a.on_fail.clone());
    (s.constraints, s.deny, s.before, s.after, s.meta) = (a.constraints.clone(), a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
    s.task = Some(Box::new(a.clone()));
    s
}

fn script(spec: &WorkflowSpec, id: &str, a: &ScriptAtom) -> Node {
    let mut s = base(spec, id, &a.name, Kind::Script, a.contract());
    (s.run, s.constraints, s.deny, s.before, s.after, s.meta) =
        (a.run.clone(), a.constraints.clone(), a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
    s
}

fn gate(spec: &WorkflowSpec, id: &str, a: &GateAtom) -> Node {
    let mut s = base(spec, id, &a.name, Kind::Gate, a.contract());
    (s.question, s.doc, s.prepare, s.owner, s.go_live) = (a.question.clone(), a.doc.clone(), a.prepare.clone(), a.owner.clone(), a.go_live);
    (s.deny, s.before, s.after, s.meta) = (a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
    s
}

fn condition(spec: &WorkflowSpec, id: &str, a: &ConditionAtom) -> Node {
    let mut s = base(spec, id, &a.name, Kind::Condition, a.contract());
    (s.before, s.after, s.meta) = (a.before.clone(), a.after.clone(), a.meta.clone());
    s
}

fn exam(spec: &WorkflowSpec, id: &str, a: &ExamAtom) -> Node {
    let mut s = base(spec, id, &a.name, Kind::Exam, a.contract());
    let mut set = s.settings.take().unwrap_or_default();
    (set.worker, set.critic, set.retry, set.timeout) = (a.worker.clone(), a.critic.clone(), a.retry.clone(), a.timeout);
    s.settings = (set != AtomSettings::default()).then_some(set);
    (s.examinee, s.answers, s.grader, s.repairer, s.rounds) =
        (a.examinee.clone(), a.answers.clone(), a.grader.clone(), a.repairer.clone(), a.rounds);
    (s.fresh, s.findings_ids, s.dispute, s.repairs) = (a.fresh.clone(), a.findings_ids.clone(), a.dispute.clone(), a.max);
    (s.constraints, s.deny, s.before, s.after, s.meta) = (a.constraints.clone(), a.deny.clone(), a.before.clone(), a.after.clone(), a.meta.clone());
    s
}

fn skip(spec: &WorkflowSpec, id: &str, a: &SkipAtom) -> Node {
    let mut s = base(spec, id, &a.name, Kind::Skip, Contract::default());
    s.meta = a.meta.clone();
    s
}

/// The tries of one task ([`is_tries`]): the first try is the atom; each later one sets its `worker` and `max`.
fn one_tasks_tries(spec: &WorkflowSpec, id: &str, items: &[Workflow]) -> Node {
    let tries: Vec<&TaskAtom> = items.iter().filter_map(|t| if let Workflow::Task(a) = t { Some(a.as_ref()) } else { None }).collect();
    let mut s = agent(spec, id, tries[0]);
    let mut specs = vec![TrySpec::Agent(AgentTry::default())];
    for t in tries.iter().skip(1) {
        let w = t.worker.clone().unwrap_or_default();
        specs.push(TrySpec::Agent(AgentTry { model: w.model, effort: w.effort, agent: w.agent, repairs: t.max, ..AgentTry::default() }));
    }
    let mut set = s.settings.take().unwrap_or_default();
    set.choice = Some(specs);
    s.settings = Some(set);
    s
}
