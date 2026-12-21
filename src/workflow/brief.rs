//! An atom's brief, put together: its own task with sections after it, or before it for what is new in a
//! session that continues the atom's own (a review, a note, the changes since), which a worker reads first
//! where it takes the rest for known and skims it; what leads also goes into such a session's opening message.

use anyhow::anyhow;

use crate::driver::{Fatal, Atom};

/// The atom's own task with `section` added at its end.
pub fn with_section(step: &Atom, section: &str) -> Result<Atom, Fatal> {
    if section.trim().is_empty() {
        return Ok(step.clone());
    }
    Ok(joined(step, format!("{}\n\n{section}\n", prompt_of(step)?)))
}

/// `step` with `text` as its prompt, remembering the file its prompt was read from for the prompt ledger.
fn joined(step: &Atom, text: String) -> Atom {
    let source = step.prompt_file.clone().or_else(|| step.prompt_source.clone());
    Atom { prompt_source: source, ..step.clone().prompt(text) }
}

/// The atom's own task with `section` before it, and `section` as the atom's news: a session that continues
/// the atom's own gets it in its opening message too.
pub fn with_lead(step: &Atom, section: &str) -> Result<Atom, Fatal> {
    Ok(joined(step, format!("{section}\n\n{}\n", prompt_of(step)?)).news(section))
}

/// The brief's section on the work stopped sessions of step `step` left (none when they left nothing to take): the
/// refs, what each changed against its base, and how to take what holds. rlt never merges it itself.
pub fn stopped_section(dir: &std::path::Path, step: &str) -> String {
    let found = crate::git::stopped_work(dir, step);
    if found.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "## Work a stopped session left\n\nAn earlier session of this atom was stopped before its work was verified \
         or merged. What it did is kept on the refs below, and rlt does not merge it: you decide what of it holds. \
         Look with `git diff <base> <ref>` (all of it) or `git show <ref>:<path>` (a file); take a file as it is with \
         `git checkout <ref> -- <path>`. Take only what this task needs and is right, and check it like your own \
         work.\n");
    for s in found {
        out.push_str(&format!("\n### {} (changes against {})\n\n```\n{}\n```\n", s.name, s.base, s.stat));
    }
    out
}

/// The atom's brief as it stands: its prompt, or its prompt file read now.
pub fn prompt_of(step: &Atom) -> Result<String, Fatal> {
    match &step.prompt_file {
        Some(file) => {
            let text = std::fs::read_to_string(file).map_err(|e| anyhow!("reading {file}: {e}"))?;
            Ok(crate::core::vars::apply(&text).map_err(|e| anyhow!("{file}: {e}"))?)
        }
        None => Ok(step.prompt.clone().unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A section goes after the task, a lead before it; a task in a file is read; an empty section adds nothing.
    #[test]
    fn sections_go_after_and_leads_before_the_task() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("task.md");
        std::fs::write(&file, "Do it.").unwrap();
        let step = Atom::new("1 Do").prompt_file(file.display().to_string());
        let both = with_lead(&with_section(&step, "## After").unwrap(), "## Before").unwrap();
        assert_eq!(both.prompt.as_deref(), Some("## Before\n\nDo it.\n\n## After\n\n"));
        assert_eq!(both.news.as_deref(), Some("## Before"), "what leads is what is new");
        assert_eq!(with_lead(&both, "## Review").unwrap().news.as_deref(), Some("## Review"), "the latest lead");
        assert_eq!(with_section(&step, " ").unwrap().prompt_file, step.prompt_file);
    }
}
