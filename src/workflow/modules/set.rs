//! The modules a workflow sees: the ones it declares (a workflow file's `modules:`, `Relentless::modules`) and, loaded
//! from their paths, every module they depend on. Rule 2 — the dependencies form no cycle — is checked when the set is
//! made; [`Modules::lookup`] is the one place a module is found by its name.

use std::collections::BTreeMap;
use std::path::Path;

use super::Module;
use crate::problem::Problem;

/// The modules by name, and the ones the top-level workflow declares.
#[derive(Debug, Clone, Default)]
pub struct Modules {
    by_name: BTreeMap<String, Module>,
    top: Vec<String>,
}

impl Modules {
    /// The set of a workflow file: each folder of `paths` (its `modules:`, relative to `base`, the file's folder) and their
    /// dependencies; the problems of loading them and of rule 2.
    pub fn load(base: &Path, paths: &[String]) -> (Modules, Vec<Problem>) {
        let (mut set, mut p) = (Modules::default(), vec![]);
        for (i, path) in paths.iter().enumerate() {
            match Module::load(&base.join(path)) {
                Ok(m) => set.add(m, &format!("modules[{i}]"), &mut p),
                Err(e) => p.push(Problem::new(format!("modules[{i}]"), e)),
            }
        }
        set.close(&mut p);
        (set, p)
    }

    /// The set of modules given in Rust: they are the top-level workflow's; a dependency none of them is named after is
    /// loaded from its path. The problems of loading and of rule 2.
    pub fn of(modules: impl IntoIterator<Item = Module>) -> (Modules, Vec<Problem>) {
        let (mut set, mut p) = (Modules::default(), vec![]);
        for (i, m) in modules.into_iter().enumerate() {
            set.add(m, &format!("modules[{i}]"), &mut p);
        }
        set.close(&mut p);
        (set, p)
    }

    /// Whether the set has no module.
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// The names the top-level workflow may import from.
    pub fn top(&self) -> &[String] {
        &self.top
    }

    /// The module `name` as a workflow that declares `declared` sees it: the exact name among its declared modules (rule
    /// 1). The resolver of stage 9 replaces this lookup.
    pub fn lookup(&self, declared: &[String], name: &str) -> Result<&Module, String> {
        let Some(m) = self.by_name.get(name) else {
            return Err(format!("no module named `{name}` (declared: {})", list(declared)));
        };
        if !declared.iter().any(|d| d == name) {
            return Err(format!("`{name}` is not among the modules this workflow declares ({}): a workflow imports only from \
                                the modules it declares (rule 1)", list(declared)));
        }
        Ok(m)
    }

    /// The top-level module `m`, unless one of its name is there already.
    fn add(&mut self, m: Module, at: &str, p: &mut Vec<Problem>) {
        if let Some(old) = self.by_name.get(&m.name) {
            if old.dir != m.dir {
                p.push(Problem::new(at, format!("two modules named `{}`: {} and {}", m.name, old.dir.display(), m.dir.display())));
            }
            return;
        }
        self.top.push(m.name.clone());
        self.by_name.insert(m.name.clone(), m);
    }

    /// Every dependency loaded from its path, then rule 2 checked.
    fn close(&mut self, p: &mut Vec<Problem>) {
        let mut todo: Vec<String> = self.by_name.keys().cloned().collect();
        while let Some(name) = todo.pop() {
            let m = self.by_name[&name].clone();
            for (i, d) in m.dependencies.iter().enumerate() {
                // shortcut: a module of that name already in the set is the one meant (the lookup is by name); stage 9 pins it
                if self.by_name.contains_key(&d.name) {
                    continue;
                }
                let at = format!("{}.dependencies[{i}]", m.name);
                match Module::load(&m.dir.join(&d.path)) {
                    Ok(dep) if dep.name == d.name => {
                        todo.push(dep.name.clone());
                        self.by_name.insert(dep.name.clone(), dep);
                    }
                    Ok(dep) => p.push(Problem::new(at, format!("names `{}`, but the module in {} is `{}`", d.name, d.path, dep.name))),
                    Err(e) => p.push(Problem::new(at, e)),
                }
            }
        }
        if let Some(cycle) = self.cycle() {
            p.push(Problem::new("modules", format!("the module dependencies form a cycle: {} (rule 2)", cycle.join(" → "))));
        }
    }

    /// A cycle of the dependency graph, as the path that closes it (`a → b → a`); none when it is a DAG.
    fn cycle(&self) -> Option<Vec<String>> {
        let mut done = vec![];
        for start in self.by_name.keys() {
            let mut path = vec![];
            if let Some(c) = self.cycle_from(start, &mut path, &mut done) {
                return Some(c);
            }
        }
        None
    }

    /// A cycle through `name` reached along `path`, depth first; `done` holds the modules already cleared.
    fn cycle_from(&self, name: &str, path: &mut Vec<String>, done: &mut Vec<String>) -> Option<Vec<String>> {
        if let Some(i) = path.iter().position(|n| n == name) {
            let mut c = path[i..].to_vec();
            c.push(name.to_string());
            return Some(c);
        }
        if done.iter().any(|n| n == name) {
            return None;
        }
        let m = self.by_name.get(name)?;
        path.push(name.to_string());
        for d in &m.dependencies {
            if let Some(c) = self.cycle_from(&d.name, path, done) {
                return Some(c);
            }
        }
        path.pop();
        done.push(name.to_string());
        None
    }
}

/// Names as a message lists them; none: `none`.
fn list(names: &[String]) -> String {
    if names.is_empty() {
        return "none".into();
    }
    names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
}
