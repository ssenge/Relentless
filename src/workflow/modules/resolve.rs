//! Each `import` of a term resolved against the module set: the module by its name ([`Modules::lookup`], which holds
//! rule 1), the export by its name, the export's term read from its module (its named atoms inlined, its paths rebased
//! to the module's folder, its own imports resolved in its module's scope) and the `postcondition` slot added to it when
//! the export is an atom. A problem inside a module's export sits at `<module>.<export>.<path>`.

use super::rebase::rebase;
use super::{Export, Module, Modules};
use crate::problem::Problem;
use crate::workflow::process::format::Check;
use crate::workflow::term::{AgentAtom, Import, Workflow};

impl Modules {
    /// Every `import` of `w` (rooted at `at`, a term of the top-level workflow) resolved in place; why one can't be.
    pub fn resolve(&self, w: &mut Workflow, at: &str) -> Vec<Problem> {
        let mut p = vec![];
        self.resolve_in(w, at, self.top(), &mut vec![], &mut p);
        p
    }

    /// `imp` resolved for the top-level workflow: the import with its export's term, or why it has none.
    pub fn import(&self, imp: &Import) -> Result<Workflow, Vec<Problem>> {
        let (mut imp, mut p) = (imp.clone(), vec![]);
        self.expand(&mut imp, "import", self.top(), &mut vec![], &mut p);
        if p.is_empty() {
            Ok(Workflow::Import(Box::new(imp)))
        } else {
            Err(p)
        }
    }

    /// The imports of `w` at `at` resolved as a workflow that declares `declared` sees them; `stack` the exports being
    /// resolved (one that imports itself again is a cycle).
    fn resolve_in(&self, w: &mut Workflow, at: &str, declared: &[String], stack: &mut Vec<String>, p: &mut Vec<Problem>) {
        if let Workflow::Import(imp) = w {
            if imp.resolved.is_none() {
                self.expand(imp, &format!("{at}.import"), declared, stack, p);
            }
            return;
        }
        for (key, child) in w.children_mut() {
            self.resolve_in(child, &format!("{at}.{key}"), declared, stack, p);
        }
    }

    /// `imp` at `at` resolved: its module looked up, its export's term read and resolved, its slot filled.
    fn expand(&self, imp: &mut Import, at: &str, declared: &[String], stack: &mut Vec<String>, p: &mut Vec<Problem>) {
        let Some((module, export)) = imp.parts() else {
            return p.push(Problem::new(at, format!("`{}` names no export: an import is `<module>.<export>`", imp.name)));
        };
        let m = match self.lookup(declared, module) {
            Ok(m) => m,
            Err(e) => return p.push(Problem::new(at, e)),
        };
        if stack.contains(&imp.name) {
            return p.push(Problem::new(at, format!("`{}` imports itself again: {} → {}", imp.name, stack.join(" → "), imp.name)));
        }
        let mut term = match term_of(m, export) {
            Ok(t) => t,
            Err(e) => return p.push(Problem::new(at, e)),
        };
        stack.push(imp.name.clone());
        self.resolve_in(&mut term, &imp.name, &m.declared(), stack, p);
        stack.pop();
        if let Some(post) = postcondition_of(&mut term) {
            post.append(&mut imp.slots.postcondition);
        }
        imp.resolved = Some(Box::new(term));
    }
}

/// The term `m` exports as `export`, its named atoms inlined and its paths rebased to `m`'s folder.
fn term_of(m: &Module, export: &str) -> Result<Workflow, String> {
    let Some(e) = m.exports.get(export) else {
        let there: Vec<String> = m.exports.keys().map(|k| format!("`{k}`")).collect();
        return Err(format!("module `{}` exports no `{export}` (it exports: {})", m.name, there.join(", ")));
    };
    let mut term = match e {
        Export::Term(w) => w.as_ref().clone(),
        Export::File { file, atom } => from_file(m, file, atom.as_deref())?,
    };
    rebase(&mut term, &m.dir);
    Ok(term)
}

/// The term of the workflow file `file` of `m` (or its atom `atom`), each atom it names by its name inlined.
fn from_file(m: &Module, file: &str, atom: Option<&str>) -> Result<Workflow, String> {
    let path = m.dir.join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("module `{}`: {}: {e}", m.name, path.display()))?;
    let f = crate::workflow::term::parse(&text).map_err(|ps| {
        let lines: Vec<String> = ps.iter().map(ToString::to_string).collect();
        format!("module `{}`: {}: {}", m.name, path.display(), lines.join("; "))
    })?;
    let mut term = match atom {
        Some(a) => Workflow::Ref(a.to_string()),
        None => f.workflow.ok_or_else(|| format!("module `{}`: {} has no `workflow:`", m.name, path.display()))?,
    };
    inline(&mut term, &f.atoms).map_err(|n| format!("module `{}`: {} has no atom `{n}` under `atoms:`", m.name, path.display()))?;
    Ok(term)
}

/// Each name of an atom in `w` replaced by the atom (its id its name); the name none of `atoms` has, if one.
fn inline(w: &mut Workflow, atoms: &std::collections::BTreeMap<String, AgentAtom>) -> Result<(), String> {
    if let Workflow::Ref(name) = w {
        let a = atoms.get(name.as_str()).ok_or_else(|| name.clone())?;
        *w = Workflow::Agent(Box::new(AgentAtom { id: Some(name.clone()), ..a.clone() }));
        return Ok(());
    }
    for (_, child) in w.children_mut() {
        inline(child, atoms)?;
    }
    Ok(())
}

/// The postcondition of an atom; none for a combinator (whose slot is checked after it as a whole).
fn postcondition_of(w: &mut Workflow) -> Option<&mut Vec<Check>> {
    Some(match w {
        Workflow::Agent(a) => &mut a.postcondition,
        Workflow::Script(a) => &mut a.postcondition,
        Workflow::Gate(a) => &mut a.postcondition,
        Workflow::Condition(a) => &mut a.postcondition,
        Workflow::Exam(a) => &mut a.postcondition,
        Workflow::Func(f) => &mut f.contract.postcondition,
        _ => return None,
    })
}
