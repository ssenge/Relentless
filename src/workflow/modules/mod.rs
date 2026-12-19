//! Modules (rework stage 7): a module is a folder with a `module.yaml` — its `name`, `version`, the modules it depends on
//! (`dependencies: [{name, path}]`, each path relative to the module's folder) and its `exports`, each a workflow file of
//! the module (its `workflow:` term) or a named atom of one (`<file>#<atom>`). A [`Module`] is loaded from its folder
//! ([`Module::load`]) or built in Rust ([`Module::new`]). The set a workflow sees is [`Modules`] (`set.rs`); an `import`
//! node is resolved against it (`resolve.rs`): rule 1 (a workflow imports only from the modules it declares) and rule 2
//! (the dependencies form no cycle) are checked there.
//!
//! The lookup is an exact name among the declared modules ([`Modules::lookup`]); the resolver of stage 9 replaces it.

mod rebase;
mod resolve;
mod set;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Deserialize;

pub use set::Modules;

use crate::workflow::term::Workflow;

/// The manifest file of a module, in its folder.
pub const MANIFEST: &str = "module.yaml";

/// A module this one depends on: its name and its folder (relative to this module's).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub name: String,
    pub path: String,
}

/// What a module exports under a name: a workflow file of the module (its term, or one of its named atoms), or a term
/// built in Rust.
#[derive(Debug, Clone)]
pub enum Export {
    /// `<file>[#<atom>]`, the file relative to the module's folder
    File { file: String, atom: Option<String> },
    Term(Box<Workflow>),
}

impl Export {
    /// The export `<file>[#<atom>]` as `module.yaml` writes it.
    pub fn parse(spec: &str) -> Export {
        match spec.split_once('#') {
            Some((file, atom)) => Export::File { file: file.into(), atom: Some(atom.into()) },
            None => Export::File { file: spec.into(), atom: None },
        }
    }
}

/// `module.yaml`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    version: String,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    #[serde(default)]
    exports: BTreeMap<String, String>,
}

/// A module: its name, version, folder, the modules it depends on and what it exports.
#[derive(Debug, Clone)]
pub struct Module {
    pub name: String,
    pub version: String,
    /// where its files are: its atoms' prompts, scripts and evaluators resolve here
    pub dir: PathBuf,
    pub dependencies: Vec<Dependency>,
    pub exports: BTreeMap<String, Export>,
}

impl Module {
    /// The module `name` at `version` whose files are in `dir`, depending on nothing and exporting nothing yet.
    pub fn new(name: impl Into<String>, version: impl Into<String>, dir: impl Into<PathBuf>) -> Module {
        Module { name: name.into(), version: version.into(), dir: dir.into(), dependencies: vec![], exports: BTreeMap::new() }
    }

    /// The module whose folder is `dir`, read from its `module.yaml`.
    pub fn load(dir: &Path) -> Result<Module, String> {
        let file = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let m: Manifest = serde_yaml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if m.name.contains('.') || m.name.is_empty() {
            return Err(format!("{}: a module's name is a word without dots (`{}`)", file.display(), m.name));
        }
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let exports = m.exports.iter().map(|(k, v)| (k.clone(), Export::parse(v))).collect();
        Ok(Module { name: m.name, version: m.version, dir, dependencies: m.dependencies, exports })
    }

    /// This module depending on the module `name` in the folder `path` (relative to this module's).
    pub fn depends_on(mut self, name: impl Into<String>, path: impl Into<String>) -> Module {
        self.dependencies.push(Dependency { name: name.into(), path: path.into() });
        self
    }

    /// This module exporting the term `w` as `name`.
    pub fn export(mut self, name: impl Into<String>, w: impl Into<Workflow>) -> Module {
        self.exports.insert(name.into(), Export::Term(Box::new(w.into())));
        self
    }

    /// This module exporting `spec` (`<file>[#<atom>]`, the file relative to its folder) as `name`.
    pub fn export_file(mut self, name: impl Into<String>, spec: &str) -> Module {
        self.exports.insert(name.into(), Export::parse(spec));
        self
    }

    /// The names of the modules it declares: the only ones its workflows import from (rule 1).
    pub fn declared(&self) -> Vec<String> {
        self.dependencies.iter().map(|d| d.name.clone()).collect()
    }
}
