//! The `import` node of a term: an export of a module (`import: greet.hello`, `<module>.<export>`), the variables bound
//! for it (`with:`) and its slots filled by the caller (`slots:`). Which module and which export the name means is the
//! module set's business ([`crate::workflow::modules`]); once resolved, the export's term sits in [`Import::resolved`].

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use super::node::Workflow;
use crate::workflow::process::format::Check;

/// An export's parameters, filled by its caller. The one kind built: `postcondition`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Slots {
    /// conditions ADDED to the export's postcondition (it only gets stronger); the evaluators they name resolve in the
    /// caller's scope
    #[serde(default)]
    pub postcondition: Vec<Check>,
}

impl Slots {
    /// Whether no slot is filled.
    pub fn is_empty(&self) -> bool {
        self.postcondition.is_empty()
    }
}

/// An export of a module, used where the node stands.
#[derive(Debug, Clone, Default)]
pub struct Import {
    /// `<module>.<export>`
    pub name: String,
    /// variables bound for the imported workflow (like `vars:`)
    pub with: BTreeMap<String, String>,
    /// the export's parameters, filled here
    pub slots: Slots,
    /// the export's term once resolved: its paths rebased to its module's folder, its own imports resolved and, when it
    /// is an atom, the `postcondition` slot added to its own postcondition (the slot is then empty)
    pub resolved: Option<Box<Workflow>>,
}

impl Import {
    /// The export `name` (`<module>.<export>`), nothing bound, no slot filled.
    pub fn new(name: impl Into<String>) -> Import {
        Import { name: name.into(), ..Import::default() }
    }

    /// This import with the variable `name` bound to `value` for the imported workflow.
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Import {
        self.with.insert(name.into(), value.into());
        self
    }

    /// This import with `check` added to the export's postcondition (the `postcondition` slot): an evaluator's name (in the
    /// caller's scope), else a command that is met when it exits 0.
    pub fn post(mut self, check: impl Into<String>) -> Import {
        self.slots.postcondition.push(Check::Command(check.into()));
        self
    }

    /// The module and the export the name says: the module is everything before the first dot.
    pub fn parts(&self) -> Option<(&str, &str)> {
        self.name.split_once('.').filter(|(m, e)| !m.is_empty() && !e.is_empty())
    }
}

impl From<&str> for Import {
    fn from(name: &str) -> Import {
        Import::new(name)
    }
}

impl From<Import> for Workflow {
    fn from(i: Import) -> Workflow {
        Workflow::Import(Box::new(i))
    }
}
