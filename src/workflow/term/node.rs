//! The term of a workflow file: [`Workflow`], its atoms and combinators, and how a YAML node reads into one. A node is
//! an atom's name (a string), or a mapping with exactly one head key (`agent`, `script`, `gate`, `condition`, `exam`,
//! `skip`, `seq`, `until`, `when`, `choice`, `par`, `each`, `attempt`, `import`) and the keys that go with that head. Every
//! refusal names the key, and `serde_path_to_error` names the node, so `rlt check` points at the place.

use schemars::JsonSchema;
use serde::Deserialize;

use std::collections::BTreeMap;

use super::atoms::{AgentAtom, ConditionAtom, ExamAtom, GateAtom, ScriptAtom, SkipAtom};
use super::import::{Import, Slots};
use crate::workflow::runner::format::{Items, Parallel};

/// A condition: an expression in the condition language of `abort_if` (`tests_pass AND lint_clean`,
/// `coverage >= 80`); a bare evaluator name means "this evaluator is met", compared to a number its value.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Condition(pub String);

impl Condition {
    /// The expression as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One condition or several that must all hold.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Conditions {
    One(Condition),
    All(Vec<Condition>),
}

impl Conditions {
    /// The conditions, in order.
    pub fn all(&self) -> Vec<String> {
        match self {
            Conditions::One(c) => vec![c.0.clone()],
            Conditions::All(cs) => cs.iter().map(|c| c.0.clone()).collect(),
        }
    }
}

/// A named `seq` (a phase): its id, name, the commands before and after it, and what the views show of it.
#[derive(Debug, Clone, Default)]
pub struct SeqHead {
    pub id: Option<String>,
    pub name: Option<String>,
    pub before: Vec<String>,
    pub after: Vec<String>,
    pub meta: Option<serde_yaml::Value>,
    /// what the workflow reads from outside it (globs): what an atom may read before any atom writes it
    pub reads: Option<Vec<String>>,
}

/// A workflow: an atom, a reference to a named atom, or a combinator of workflows.
#[derive(Debug, Clone)]
pub enum Workflow {
    /// the name of an atom under `atoms:`
    Ref(String),
    Agent(Box<AgentAtom>),
    Script(Box<ScriptAtom>),
    Gate(Box<GateAtom>),
    Condition(Box<ConditionAtom>),
    Exam(Box<ExamAtom>),
    Skip(Box<SkipAtom>),
    /// the items in order; with an `id` and a `name`, a phase
    Seq { head: SeqHead, items: Vec<Workflow> },
    /// the body again and again until the condition holds, at most `max` times
    Until { condition: Condition, body: Box<Workflow>, max: Option<u32> },
    /// the body when the conditions hold, else `otherwise`
    When { condition: Conditions, body: Box<Workflow>, otherwise: Option<Box<Workflow>> },
    /// the items in order, each an attempt, until one meets `until` (or its own postcondition): the choice
    Choice { items: Vec<Workflow>, until: Option<Condition> },
    /// the items at once, as lanes
    Par { id: Option<String>, name: Option<String>, lanes: Option<Parallel>, items: Vec<Workflow> },
    /// the body once per item of a list
    Each { id: Option<String>, name: Option<String>, lanes: Option<Parallel>, items_source: Items, body: Box<Workflow> },
    /// the body as one attempt: kept when `keep_if` holds, else rolled back
    Attempt { body: Box<Workflow>, keep_if: Option<Condition> },
    /// an export of a module (`<module>.<export>`), with its variables and slots
    Import(Box<Import>),
}

/// A term node as a mapping: every key any head takes; [`Workflow::from_map`] checks which go together.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeMap {
    /// an agent's work, verified by its postcondition
    pub agent: Option<AgentAtom>,
    /// a command run in the project
    pub script: Option<ScriptAtom>,
    /// a human's decision
    pub gate: Option<GateAtom>,
    /// a condition a human makes true outside the run
    pub condition: Option<ConditionAtom>,
    /// an exam: an examinee answers, a grader grades, a repairer repairs
    pub exam: Option<ExamAtom>,
    /// a place kept in the order, not run
    pub skip: Option<SkipAtom>,
    /// workflows in order
    pub seq: Option<Vec<Workflow>>,
    /// repeat `do` until this condition holds (with `do`), or end a `choice` when it holds
    pub until: Option<Condition>,
    /// run `do` when these conditions hold
    pub when: Option<Conditions>,
    /// workflows tried in order, each an attempt
    pub choice: Option<Vec<Workflow>>,
    /// workflows at once
    pub par: Option<Vec<Workflow>>,
    /// `do` once per item of a list
    pub each: Option<Items>,
    /// one attempt of a workflow
    pub attempt: Option<Box<Workflow>>,
    /// an export of a module the workflow declares: `<module>.<export>`
    pub import: Option<String>,
    /// the variables an `import` binds for the imported workflow
    #[serde(default)]
    pub with: BTreeMap<String, String>,
    /// an `import`'s slots: the export's parameters, filled here (`postcondition:` adds to its postcondition)
    pub slots: Option<Slots>,
    /// the body of `until`, `when` and `each`
    #[serde(rename = "do")]
    pub body: Option<Box<Workflow>>,
    /// what `when` runs when its conditions do not hold
    pub otherwise: Option<Box<Workflow>>,
    /// the most times `until` runs its body
    pub max: Option<u32>,
    /// the condition an `attempt` is kept on
    pub keep_if: Option<Condition>,
    /// a `seq`'s, `par`'s or `each`'s id
    pub id: Option<String>,
    /// a `seq`'s, `par`'s or `each`'s name
    pub name: Option<String>,
    /// commands before a `seq` (a phase)
    #[serde(default)]
    pub before: Vec<String>,
    /// commands after a `seq` (a phase)
    #[serde(default)]
    pub after: Vec<String>,
    /// what the views show of a `seq` (a phase)
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub meta: Option<serde_yaml::Value>,
    /// how a `par`'s or `each`'s items run as lanes: `{ max, fail_fast, seed, target }`
    pub lanes: Option<Parallel>,
    /// what a `seq` reads from outside it (globs); at `workflow:`, what the whole workflow reads from outside
    pub reads: Option<Vec<String>>,
}

/// The head keys, in the order a message lists them.
const HEADS: [&str; 14] = ["agent", "script", "gate", "condition", "exam", "skip", "seq", "until", "when", "choice", "par", "each", "attempt",
                           "import"];

impl NodeMap {
    /// The head keys present: `until` is a head only without `choice` (where it is the choice's condition).
    fn heads(&self) -> Vec<&'static str> {
        let on = [self.agent.is_some(), self.script.is_some(), self.gate.is_some(), self.condition.is_some(),
                  self.exam.is_some(), self.skip.is_some(), self.seq.is_some(), self.until.is_some() && self.choice.is_none(),
                  self.when.is_some(), self.choice.is_some(), self.par.is_some(), self.each.is_some(), self.attempt.is_some(),
                  self.import.is_some()];
        HEADS.iter().zip(on).filter(|(_, on)| *on).map(|(h, _)| *h).collect()
    }

    /// The companion keys present (all but the heads).
    fn companions(&self) -> Vec<&'static str> {
        let on = [("do", self.body.is_some()), ("otherwise", self.otherwise.is_some()), ("max", self.max.is_some()),
                  ("keep_if", self.keep_if.is_some()), ("id", self.id.is_some()), ("name", self.name.is_some()),
                  ("before", !self.before.is_empty()), ("after", !self.after.is_empty()), ("meta", self.meta.is_some()),
                  ("lanes", self.lanes.is_some()), ("until", self.until.is_some() && self.choice.is_some()),
                  ("with", !self.with.is_empty()), ("slots", self.slots.is_some()), ("reads", self.reads.is_some())];
        on.iter().filter(|(_, on)| *on).map(|(k, _)| *k).collect()
    }
}

/// The keys that go with a head, and the ones it needs.
fn takes(head: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match head {
        "seq" => (&["id", "name", "before", "after", "meta", "reads"], &[]),
        "until" => (&["do", "max"], &["do"]),
        "when" => (&["do", "otherwise"], &["do"]),
        "choice" => (&["until"], &[]),
        "par" => (&["id", "name", "lanes"], &[]),
        "each" => (&["do", "id", "name", "lanes"], &["do"]),
        "attempt" => (&["keep_if"], &[]),
        "import" => (&["with", "slots"], &[]),
        _ => (&[], &[]),
    }
}

impl Workflow {
    /// The term a mapping node says, or why it says none: not exactly one head, a key that doesn't go with the head, a
    /// key the head needs missing.
    pub fn from_map(m: NodeMap) -> Result<Workflow, String> {
        let heads = m.heads();
        let head = match heads.as_slice() {
            [one] => *one,
            [] => return Err(format!("a term is an atom's name or exactly one of {}", quoted(&HEADS))),
            many => return Err(format!("a term has exactly one of {}; this one has {}", quoted(&HEADS), quoted(many))),
        };
        let (allowed, needed) = takes(head);
        let present = m.companions();
        if let Some(k) = present.iter().find(|k| !allowed.contains(k)) {
            return Err(format!("`{k}` doesn't go with `{head}`{}", match allowed {
                [] => String::new(),
                a => format!(" (it takes {})", quoted(a)),
            }));
        }
        if let Some(k) = needed.iter().find(|k| !present.contains(k)) {
            return Err(format!("`{head}` needs `{k}`"));
        }
        Ok(Self::build(head, m))
    }

    /// The term of a mapping already checked by [`Self::from_map`].
    fn build(head: &str, m: NodeMap) -> Workflow {
        let NodeMap { agent, script, gate, condition, exam, skip, seq, until, when, choice, par, each, attempt, import, with, slots,
                      body, otherwise, max, keep_if, id, name, before, after, meta, lanes, reads } = m;
        let body = || body.expect("checked: the head needs `do`");
        match head {
            "agent" => Workflow::Agent(Box::new(agent.unwrap_or_default())),
            "script" => Workflow::Script(Box::new(script.unwrap_or_default())),
            "gate" => Workflow::Gate(Box::new(gate.unwrap_or_default())),
            "condition" => Workflow::Condition(Box::new(condition.unwrap_or_default())),
            "exam" => Workflow::Exam(Box::new(exam.unwrap_or_default())),
            "skip" => Workflow::Skip(Box::new(skip.unwrap_or_default())),
            "seq" => Workflow::Seq { head: SeqHead { id, name, before, after, meta, reads }, items: seq.unwrap_or_default() },
            "until" => Workflow::Until { condition: until.expect("the head"), body: body(), max },
            "when" => Workflow::When { condition: when.expect("the head"), body: body(), otherwise },
            "choice" => Workflow::Choice { items: choice.unwrap_or_default(), until },
            "par" => Workflow::Par { id, name, lanes, items: par.unwrap_or_default() },
            "each" => Workflow::Each { body: body(), id, name, lanes, items_source: each.expect("the head") },
            "import" => Workflow::Import(Box::new(Import { name: import.expect("the head"), with, slots: slots.unwrap_or_default(),
                                                           resolved: None })),
            _ => Workflow::Attempt { body: attempt.expect("the head"), keep_if },
        }
    }
}

impl Workflow {
    /// The terms right inside this one, each with its key as a path segment (`seq[0]`, `do`, `otherwise`); an import's resolved
    /// term is not among them (it is its module's).
    pub fn children_mut(&mut self) -> Vec<(String, &mut Workflow)> {
        fn list<'a>(key: &str, items: &'a mut [Workflow]) -> Vec<(String, &'a mut Workflow)> {
            items.iter_mut().enumerate().map(|(i, t)| (format!("{key}[{i}]"), t)).collect()
        }
        match self {
            Workflow::Seq { items, .. } => list("seq", items),
            Workflow::Choice { items, .. } => list("choice", items),
            Workflow::Par { items, .. } => list("par", items),
            Workflow::Until { body, .. } | Workflow::Each { body, .. } => vec![("do".into(), body.as_mut())],
            Workflow::Attempt { body, .. } => vec![("attempt".into(), body.as_mut())],
            Workflow::When { body, otherwise, .. } => {
                let mut v = vec![("do".to_string(), body.as_mut())];
                v.extend(otherwise.as_mut().map(|o| ("otherwise".to_string(), o.as_mut())));
                v
            }
            _ => vec![],
        }
    }
}

/// `a`, `b` and `c` as a message lists keys.
fn quoted(keys: &[&str]) -> String {
    keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
}

/// A bare string is an atom's name; a mapping goes through [`NodeMap`] (so its keys keep their paths) and
/// [`Workflow::from_map`].
impl<'de> Deserialize<'de> for Workflow {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Workflow;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an atom's name, or a term (`agent`, `script`, `gate`, `seq`, `until`, …)")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Workflow, E> {
                Ok(Workflow::Ref(v.to_string()))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Workflow, A::Error> {
                let m = NodeMap::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Workflow::from_map(m).map_err(serde::de::Error::custom)
            }
        }
        d.deserialize_any(V)
    }
}

/// The schema twin of the `Deserialize` above: a name, or the mapping ([`NodeMap`]'s schema).
impl JsonSchema for Workflow {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Workflow".into()
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let map = g.subschema_for::<NodeMap>();
        schemars::json_schema!({
            "description": "A term: an atom's name under `atoms:`, or a mapping with exactly one of `agent`, `script`, `gate`, \
                            `condition`, `exam`, `skip`, `seq` (+ `reads`), `until` (+ `do`, `max`), `when` (+ `do`, `otherwise`), `choice` (+ `until`), \
                            `par`, `each` (+ `do`), `attempt` (+ `keep_if`), `import` (+ `with`, `slots`).",
            "anyOf": [{ "type": "string" }, map]
        })
    }
}
