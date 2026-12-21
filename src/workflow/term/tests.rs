//! The workflow file's term: each node parsed, the refusals at their paths, the loop shape and a process shape lowered,
//! and a shape neither engine runs refused as "not interpretable yet".

use super::*;
use crate::workflow::runner::format::Kind;

/// The file's problems as `(path, message)`.
fn problems(text: &str) -> Vec<(String, String)> {
    let p = match parse(text) {
        Ok(f) if shape(&f) == Type::Loop => to_loop(&f).err().unwrap_or_default(),
        Ok(f) => to_runner(&f).err().unwrap_or_default(),
        Err(p) => p,
    };
    p.into_iter().map(|p| (p.path, p.message)).collect()
}

/// The term of a file whose `workflow:` is `term`.
fn term(term: &str) -> Workflow {
    parse(&format!("workflow: {term}\n")).unwrap_or_else(|p| panic!("{term}: {p:?}")).workflow.unwrap()
}

/// Every atom and every combinator reads into its node.
#[test]
fn each_node_parses() {
    assert!(matches!(term("w"), Workflow::Ref(n) if n == "w"));
    assert!(matches!(term("{ task: { id: a, prompt: p.md, max: 2 } }"), Workflow::Task(a) if a.max == Some(2)));
    assert!(matches!(term("{ script: { id: s, run: x.sh } }"), Workflow::Script(s) if s.run.as_deref() == Some("x.sh")));
    assert!(matches!(term("{ gate: { id: g, question: ok?, doc: d.md } }"), Workflow::Gate(g) if g.doc.as_deref() == Some("d.md")));
    assert!(matches!(term("{ condition: { id: c } }"), Workflow::Condition(_)));
    assert!(matches!(term("{ exam: { id: e, rounds: 3 } }"), Workflow::Exam(e) if e.rounds == Some(3)));
    assert!(matches!(term("{ skip: { id: k } }"), Workflow::Skip(_)));
    let Workflow::Seq { head, items } = term("{ seq: [a, b], id: p, name: P }") else { panic!() };
    assert_eq!((head.id.as_deref(), head.name.as_deref(), items.len()), (Some("p"), Some("P"), 2));
    let Workflow::Until { condition, body, max } = term("{ seq: [w], until: \"a AND b\", max: 4 }") else { panic!() };
    assert_eq!((condition.as_str(), max), ("a AND b", Some(4)));
    assert!(matches!(*body, Workflow::Seq { .. }));
    assert!(matches!(term("{ block: \"no way on\" }"), Workflow::Block(r) if r == "no way on"));
    let Workflow::When { condition, otherwise, .. } = term("{ when: [x, y], do: w, otherwise: v }") else { panic!() };
    assert_eq!((condition.all(), otherwise.is_some()), (vec!["x".to_string(), "y".to_string()], true));
    assert!(matches!(term("{ choice: [a, b] }"), Workflow::Choice { items } if items.len() == 2));
    assert!(matches!(term("{ par: [a, b], id: p, lanes: { max: 2 } }"), Workflow::Par { lanes: Some(l), .. } if l.max == 2));
    assert!(matches!(term("{ each: { file: plan.yaml, list: order }, do: w, id: u }"), Workflow::Each { items_source, .. } if items_source.file == "plan.yaml"));
    assert!(matches!(term("{ attempt: w, keep_if: better }"), Workflow::Attempt { keep_if: Some(_), .. }));
}

/// `until` (+ `max`) goes on any node: inside an atom's mapping, where `max` then bounds the repeat (alone it is the
/// task's own rounds), and beside a combinator's head; the node reads into the `until` around it.
#[test]
fn until_goes_on_any_node() {
    let Workflow::Until { condition, body, max } = term("{ task: { prompt: p.md, until: \"tests AND r >= 80\", max: 3 } }") else { panic!() };
    assert_eq!((condition.as_str(), max), ("tests AND r >= 80", Some(3)));
    assert!(matches!(*body, Workflow::Task(a) if a.max.is_none() && a.until.is_none()));
    assert!(matches!(term("{ script: { run: x.sh, until: ok } }"), Workflow::Until { body, max: None, .. } if matches!(*body, Workflow::Script(_))));
    assert!(matches!(term("{ choice: [a, b], until: ok, max: 2 }"), Workflow::Until { body, max: Some(2), .. } if matches!(*body, Workflow::Choice { .. })));
    let refused = |t: &str| parse(&format!("workflow: {t}\n")).unwrap_err()[0].message.clone();
    assert!(refused("{ seq: [a], max: 2 }").contains("`max` goes with `until`"));
    assert!(refused("{ script: { run: x.sh, max: 2 } }").contains("`max` goes with `until`"));
    assert!(refused("{ task: { prompt: p.md }, until: ok }").contains("`until` doesn't go with `task`"));
}

/// An atom carries its contract: precondition, postcondition, invariant, reads, writes.
#[test]
fn an_atom_carries_its_contract() {
    let Workflow::Task(a) = term("{ task: { id: a, precondition: [ready], postcondition: [tests, { run: x.sh }], \
                                    invariant: { protected: [t/**] }, reads: [in.md], writes: [out.md] } }") else { panic!() };
    let c = a.contract();
    assert_eq!((c.precondition.len(), c.postcondition.len()), (1, 2));
    assert_eq!(c.invariant.unwrap().protected, ["t/**"]);
    assert_eq!((c.reads.unwrap(), c.writes.unwrap()), (vec!["in.md".to_string()], vec!["out.md".to_string()]));
}

/// A node that is not exactly one term, a companion key that doesn't go with its head, a missing `do`, and an unknown
/// key are each refused at the node's (or the key's) path.
#[test]
fn a_malformed_node_is_refused_at_its_path() {
    let at = |t: &str| problems(&format!("workflow: {{ seq: [w, {t}], until: x }}\n"));
    let one = |t: &str| at(t).into_iter().next().unwrap_or_else(|| panic!("{t}: no problem"));
    let (path, msg) = one("{ task: {}, script: {} }");
    assert_eq!(path, "workflow.seq[1]");
    assert!(msg.contains("exactly one of") && msg.contains("`task`, `script`"), "{msg}");
    assert!(one("{ id: x }").1.contains("an atom's name or exactly one of"));
    assert!(one("{ seq: [], lanes: { max: 2 } }").1.contains("`lanes` doesn't go with `seq`"));
    assert!(one("{ each: { file: x } }").1.contains("`each` needs `do`"));
    assert_eq!(one("{ task: { promt: x } }").0, "workflow.seq[1].task.promt");
    assert_eq!(one("{ sq: [] }").0, "workflow.seq[1].sq");
    assert_eq!(problems("atoms: { w: { isolation: jail } }\nworkflow: { seq: [w], until: x }\n")[0].0, "atoms.w.isolation");
}

/// The loop shape lowers onto the loop engine's walk: the top-level `until` is the Definition of Done, each entry an
/// atom's name or a bounded `until`, and the run-level blocks land where the engine reads them.
#[test]
fn the_loop_shape_lowers_onto_the_loop_engine() {
    let f = parse("atoms: { w: { prompt: go, invariant: { protected: [x] } }, r: { role: reconsider } }\n\
                   invariant: { conditions: [lint], ratchet: { cc: { direction: down } }, no_regression: false, protected: [o/**] }\n\
                   limits: { sessions: 3 }\nabort_if: over_iterations\ngroups: { q: [a, b] }\n\
                   workflow: { seq: [w, { seq: [r], until: green, max: 4 }], until: \"done AND lint\" }\n").unwrap();
    assert_eq!(shape(&f), Type::Loop);
    let cfg = to_loop(&f).unwrap();
    let s = &cfg.sequence;
    assert_eq!(s.until, "done AND lint");
    assert_eq!(s.walk.iter().map(|e| (e.atom.as_str(), e.until.as_deref(), e.max)).collect::<Vec<_>>(),
               [("w", None, None), ("r", Some("green"), Some(4))]);
    assert_eq!(s.entry_path(1), "workflow.seq[1]");
    assert_eq!((s.invariants.clone(), s.gate_regressions, s.limits.sessions), (vec!["lint".to_string()], false, Some(3)));
    assert!(s.ratchet.contains_key("cc") && s.groups.contains_key("q") && s.abort_if.is_some());
    assert_eq!((cfg.defaults.write_deny.clone(), cfg.atoms["w"].write_deny.clone()), (vec!["o/**".to_string()], vec!["x".to_string()]));
    assert_eq!(cfg.atoms["w"].prompt.as_deref(), Some("go"));
    let one = parse("atoms: { w: {} }\nworkflow: { seq: [w], until: ok }\n").unwrap();
    assert_eq!(to_loop(&one).unwrap().sequence.entry_path(0), "workflow.seq[0]");
    let none = to_loop(&parse("atoms: { w: {} }\n").unwrap()).unwrap();
    assert!(none.sequence.walk.is_empty() && none.sequence.until == "all_goals", "no term: a file of evaluators");
}

/// A process shape lowers onto the runner's phases of atoms: atoms by kind, `when` around an atom, `each` and `par`
/// as containers, a named atom by its name, the contract's keys as the atom's.
#[test]
fn a_process_shape_lowers_onto_the_process_runner() {
    let f = parse("evaluators: { worked: { command: \"true\" } }\natoms: { named: { prompt: n.md } }\n\
                   defaults: { max: 1, reads: [a] }\ntools: { run: t.sh, available: [codemod] }\n\
                   workflow:\n  seq:\n  - id: p\n    name: P\n    seq:\n    \
                   - { condition: { id: c } }\n    \
                   - { task: { id: a, postcondition: [worked, x.sh], reads: [in.md], writes: [out.md], max: 3, worker: { model: big } } }\n    \
                   - { when: \"has.sh lint\", do: { script: { id: s, run: s.sh } } }\n    \
                   - { each: { file: plan.yaml }, id: e, lanes: { max: 2 }, do: { seq: [{ task: { id: u } }, { gate: { id: g, doc: d, question: q } }] } }\n    \
                   - { par: [{ task: { id: x } }, { task: { id: y } }], id: both }\n    \
                   - named\n    \
                   - { exam: { id: ex, rounds: 2 } }\n    \
                   - { skip: { id: later } }\n").unwrap();
    assert_eq!(shape(&f), Type::Runner);
    let p = to_runner(&f).unwrap();
    let steps = &p.phases[0].nodes;
    let kinds: Vec<Kind> = steps.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [Kind::Condition, Kind::Agent, Kind::Script, Kind::Each, Kind::Par, Kind::Agent, Kind::Exam, Kind::Skip]);
    let a = &steps[1];
    assert_eq!((a.repairs, a.checks[0].evaluator(), a.checks[1].command()), (Some(3), Some("worked"), Some("x.sh")));
    let set = a.settings.as_ref().unwrap();
    assert_eq!((set.inputs.clone().unwrap(), set.outputs.clone().unwrap()), (vec!["in.md".to_string()], vec!["out.md".to_string()]));
    assert_eq!(set.worker.as_ref().unwrap().model.as_deref(), Some("big"));
    assert_eq!(steps[2].when.as_ref().unwrap().all(), ["has.sh lint"]);
    assert_eq!((steps[3].nodes.len(), steps[3].parallel.as_ref().unwrap().max), (2, 2));
    assert_eq!(steps[4].nodes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["x", "y"]);
    assert_eq!((steps[5].id.as_str(), steps[5].prompt.as_deref()), ("named", Some("n.md")));
    assert_eq!((p.settings.defaults.repairs, p.settings.defaults.inputs.clone()), (Some(1), Some(vec!["a".to_string()])));
    assert_eq!(p.choice.unwrap().tools, ["codemod"]);
}

/// A `choice` of tries of one agent atom is that atom's choice: the atom first, then each later try's worker and `max`.
#[test]
fn a_choice_of_tries_lowers_onto_the_atoms_tries() {
    use crate::workflow::runner::choice::TrySpec;
    let p = Program::parse("workflow: { seq: [{ id: p, seq: [{ choice: [{ task: { id: a } }, \
                            { task: { id: a, worker: { model: large }, max: 4 } }] }] }] }\n").unwrap();
    let tries = p.phases[0].nodes[0].settings.as_ref().unwrap().choice.clone().unwrap();
    assert_eq!(tries.len(), 2);
    assert!(matches!(&tries[1], TrySpec::Agent(t) if t.model.as_deref() == Some("large") && t.repairs == Some(4)));
}

/// A shape neither engine can run is refused at its path, saying so.
#[test]
fn a_shape_neither_engine_runs_is_not_interpretable_yet() {
    let not_yet = |text: &str| {
        let p = problems(text);
        assert!(!p.is_empty() && p.iter().all(|(_, m)| m.starts_with("not interpretable yet")), "{text}: {p:?}");
        p.into_iter().map(|(at, _)| at).collect::<Vec<_>>()
    };
    let phase = |t: &str| format!("workflow: {{ seq: [{{ id: p, seq: [{t}] }}] }}\n");
    assert_eq!(not_yet(&phase("{ attempt: w }")), ["workflow.seq[0].seq[0]"]);
    assert_eq!(not_yet(&phase("{ seq: [w], until: x }")), ["workflow.seq[0].seq[0]"]);
    assert_eq!(not_yet(&phase("{ when: x, do: { script: { id: s, run: r } }, otherwise: w }")), ["workflow.seq[0].seq[0].otherwise"]);
    assert_eq!(not_yet(&phase("{ task: { id: a, isolation: sandbox } }")), ["workflow.seq[0].seq[0].task.isolation"]);
    assert_eq!(not_yet(&phase("{ block: stop }")), ["workflow.seq[0].seq[0]"]);
    assert_eq!(not_yet("workflow: { par: [a] }\n"), ["workflow"]);
    assert_eq!(not_yet("workflow: { seq: [{ task: { id: a } }], until: x }\n"), ["workflow.seq[0]"]);
    assert_eq!(not_yet("atoms: { w: { review: true } }\nworkflow: { seq: [w], until: x }\n"), ["atoms.w.review"]);
    assert_eq!(not_yet("run: { history: h }\nworkflow: { seq: [w], until: x }\n"), ["run"]);
    assert_eq!(not_yet(&format!("hooks: {{ on_start: [x] }}\n{}", phase("{ script: { id: s, run: r } }"))), ["hooks"]);
}

/// An atom's contract lowers onto the loop engine: its precondition and postcondition as conditions, its reads and
/// writes, its invariant's conditions, ratchets and regression rule beside its protected paths. A postcondition that is
/// no condition, and a postcondition or `writes` on a `stage_only` atom (never verified on its own), are refused.
#[test]
fn an_atoms_contract_lowers_onto_the_loop_engine() {
    let f = parse("atoms: { w: { precondition: [ready], postcondition: [built, \"cov >= 80\"], reads: [in/**], writes: [src/**], \
                   invariant: { conditions: [lint], ratchet: { cc: { direction: down } }, no_regression: true, protected: [o/**] } } }\n\
                   workflow: { seq: [w], until: done }\n").unwrap();
    let c = &to_loop(&f).unwrap().atoms["w"].contract;
    assert_eq!((c.precondition.clone(), c.postcondition.clone()), (vec!["ready".to_string()], vec!["built".to_string(), "cov >= 80".to_string()]));
    assert_eq!((c.reads.clone(), c.writes.clone()), (Some(vec!["in/**".to_string()]), Some(vec!["src/**".to_string()])));
    assert_eq!((c.stays.clone(), c.ratchet.contains_key("cc"), c.no_regression), (vec!["lint".to_string()], true, true));
    let refused = problems("atoms: { w: { postcondition: [{ run: x.sh }] }, s: { stage_only: true, writes: [a], postcondition: [b] } }\n\
                            workflow: { seq: [w, s], until: done }\n");
    let at: Vec<&str> = refused.iter().map(|(at, _)| at.as_str()).collect();
    assert_eq!(at, ["atoms.s.postcondition", "atoms.s.writes", "atoms.w.postcondition[0]"]);
}

/// On the runner an atom carries its precondition, and its invariant is the run's with its own added (the run's
/// protected paths and ratchets too); an atom's own regression rule and a ratchet without a direction are refused.
#[test]
fn a_steps_invariant_on_the_runner_is_the_runs_and_its_own() {
    let p = Program::parse("invariant: { conditions: [lint], protected: [o/**] }\n\
                            workflow: { seq: [{ id: p, seq: [{ script: { id: s, run: r, precondition: [ready], \
                            invariant: { conditions: [types], ratchet: { cc: { direction: down } }, protected: [x] } } }, \
                            { script: { id: t, run: r } }] }] }\n").unwrap();
    let (s, t) = (&p.phases[0].nodes[0], &p.phases[0].nodes[1]);
    assert_eq!(s.precondition, ["ready"]);
    assert_eq!((s.invariant.conditions.clone(), s.invariant.protected.clone()), (vec!["lint".to_string(), "types".to_string()], vec!["o/**".to_string(), "x".to_string()]));
    assert!(s.invariant.ratchet.contains_key("cc"));
    assert_eq!((t.invariant.conditions.clone(), t.invariant.protected.clone()), (vec!["lint".to_string()], vec!["o/**".to_string()]));
    let refused = problems("workflow: { seq: [{ id: p, seq: [{ script: { id: s, run: r, invariant: { no_regression: true, ratchet: { cc: {} } } } }] }] }\n");
    let at: Vec<&str> = refused.iter().map(|(at, _)| at.as_str()).collect();
    assert_eq!(at, ["workflow.seq[0].seq[0].script.invariant.no_regression", "workflow.seq[0].seq[0].script.invariant.ratchet.cc"]);
}
