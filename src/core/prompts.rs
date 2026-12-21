//! Prompts, from a file or as text: ONE key each, `prompt` and `role_prompt`. A value that is one word ending in `.md`
//! (`prompts/fix.md`) names a file in the workflow's folder ([`is_file`]); anything else is the text itself. Lowered, a
//! file is the run's `prompt_file` / `role_prompt_file`.
//!
//! A prompt kept in its own file is reviewed and diffed as a document instead of as a YAML string,
//! and can be shared with other tooling. Three rules make that safe to rely on:
//!
//! - **One form per key.** Naming the inline key and its file twin in one block is a startup error
//!   (`problems`), as is a file that cannot be read — never a silent preference for one of them.
//! - **Read at session start.** [`load`] runs as each session's brief is composed, so an edited
//!   file applies from the next session; a run never has to restart to pick it up.
//! - **Recorded.** Every file read is hashed into `rlt/private/prompts.jsonl` ([`record`]), one row
//!   per session, so a run shows which version of a prompt each session was given.

use crate::core::config::{RelentlessConfig, ResolvedAtom};
use crate::problem::Problem;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One prompt file as a session read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptFile {
    /// the config key that named it: `prompt` or `role_prompt`.
    pub key: String,
    /// the resolved path that was read.
    pub path: String,
    /// lowercase hex SHA-256 of its bytes.
    pub sha256: String,
}

/// One `prompts.jsonl` row: the prompt files one session's brief was composed from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptRecord {
    pub session: u32,
    pub step: String,
    pub files: Vec<PromptFile>,
    pub ts: u64,
}

/// Whether a `prompt` value names a file: one word (no whitespace) ending in `.md`.
pub fn is_file(value: &str) -> bool {
    value.ends_with(".md") && !value.contains(char::is_whitespace)
}

/// A `prompt` value as its text and its file: one of them, by [`is_file`].
pub fn split(value: &Option<String>) -> (Option<String>, Option<String>) {
    match value {
        Some(v) if is_file(v) => (None, Some(v.clone())),
        other => (other.clone(), None),
    }
}

/// Where a configured prompt file lives: absolute as written, else relative to `rlt/`.
pub fn resolve(config_base: &Path, file: &str) -> PathBuf {
    let p = Path::new(file);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        config_base.join(p)
    }
}

/// The startup refusals for ONE inline/file pair at `at` (e.g. `steps.w`): both forms set, or a
/// file that cannot be read. `key` is the inline key's name (`prompt` / `role_prompt`).
pub fn pair_problems(at: &str, key: &str, inline: Option<&str>, file: Option<&str>, config_base: &Path) -> Vec<Problem> {
    let Some(file) = file else { return Vec::new() };
    let path = format!("{at}.{key}");
    if inline.is_some() {
        return vec![Problem::new(
            path,
            format!("`{key}` and `{key}_file` are alternatives — set one of them, not both."),
        )];
    }
    match std::fs::read_to_string(resolve(config_base, file)) {
        Ok(_) => Vec::new(),
        Err(e) => vec![Problem::new(path, format!("cannot read `{file}` ({}): {e}", resolve(config_base, file).display()))],
    }
}

/// Every prompt-file refusal in `cfg`: the `defaults:` role pair and each atom's two pairs.
pub fn problems(cfg: &RelentlessConfig, config_base: &Path) -> Vec<Problem> {
    let d = &cfg.defaults;
    let mut out =
        pair_problems("defaults", "role_prompt", d.role_prompt.as_deref(), d.role_prompt_file.as_deref(), config_base);
    for (name, b) in &cfg.atoms {
        let at = format!("atoms.{name}");
        out.extend(pair_problems(&at, "role_prompt", b.role_prompt.as_deref(), b.role_prompt_file.as_deref(), config_base));
        out.extend(pair_problems(&at, "prompt", b.prompt.as_deref(), b.prompt_file.as_deref(), config_base));
    }
    out
}

/// `step` with its file-backed prompts READ NOW into `role_prompt` / `prompt`, plus what was read.
/// A file that cannot be read is an error: a session briefed without its task does the wrong work.
pub fn load(config_base: &Path, step: &ResolvedAtom) -> Result<(ResolvedAtom, Vec<PromptFile>)> {
    let mut out = step.clone();
    let mut files = Vec::new();
    if let Some(f) = &step.role_prompt_file {
        let (text, pf) = read("role_prompt", config_base, f)?;
        out.role_prompt = Some(text);
        files.push(pf);
    }
    if let Some(f) = &step.prompt_file {
        let (text, pf) = read("prompt", config_base, f)?;
        out.prompt = Some(text);
        files.push(pf);
    }
    Ok((out, files))
}

/// Read one prompt file and hash the very bytes that were read.
fn read(key: &str, config_base: &Path, file: &str) -> Result<(String, PromptFile)> {
    let path = resolve(config_base, file);
    let bytes = std::fs::read(&path).with_context(|| format!("reading {key} `{file}` ({})", path.display()))?;
    let sha256 = crate::protect::sha256::hex(&bytes);
    let text = String::from_utf8(bytes).with_context(|| format!("{key} `{file}` is not UTF-8"))?;
    // the workflow's variables: a file is a template it wrote; inline text (a project's content) is not
    let text = crate::core::vars::apply(&text).map_err(|e| anyhow::anyhow!("{key} `{file}`: {e}"))?;
    Ok((text, PromptFile { key: key.into(), path: path.display().to_string(), sha256 }))
}

/// The prompt file a brief's text was read from ([`ResolvedAtom::prompt_source`]), hashed as it is now; none when it is
/// gone.
pub fn source(config_base: &Path, file: &str) -> Option<PromptFile> {
    let path = resolve(config_base, file);
    let bytes = std::fs::read(&path).ok()?;
    Some(PromptFile { key: "prompt".into(), path: path.display().to_string(), sha256: crate::protect::sha256::hex(&bytes) })
}

/// Append one row to `rlt/private/prompts.jsonl`. Nothing to record (no file-backed prompt) writes
/// nothing.
pub fn record(dir: &Path, session: u32, step: &str, files: &[PromptFile]) -> Result<()> {
    use std::io::Write;
    if files.is_empty() {
        return Ok(());
    }
    let path = crate::paths::prompts_jsonl(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let rec = PromptRecord { session, step: step.into(), files: files.to_vec(), ts: crate::util::now_epoch() };
    let line = serde_json::to_string(&rec).context("serializing a prompt record")?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    writeln!(f, "{line}").with_context(|| format!("appending to {}", path.display()))
}

/// Every row of `rlt/private/prompts.jsonl`, oldest first; a missing file is no rows.
pub fn read_ledger(dir: &Path) -> Vec<PromptRecord> {
    std::fs::read_to_string(crate::paths::prompts_jsonl(dir))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(yaml: &str) -> RelentlessConfig {
        let mut cfg: RelentlessConfig = crate::exec::config::of_text(yaml).unwrap();
        assert!(cfg.apply_roles(std::path::Path::new(".")).is_empty(), "the test config's roles must apply");
        cfg
    }

    fn base() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("steps")).unwrap();
        std::fs::write(t.path().join("steps/w.md"), "do the work\n").unwrap();
        std::fs::write(t.path().join("role.md"), "you are a tester\n").unwrap();
        t
    }

    #[test]
    fn a_relative_file_resolves_under_rlt_and_an_absolute_one_as_written() {
        assert_eq!(resolve(Path::new("/p/rlt"), "steps/w.md"), Path::new("/p/rlt/steps/w.md"));
        assert_eq!(resolve(Path::new("/p/rlt"), "/shared/w.md"), Path::new("/shared/w.md"));
    }

    #[test]
    fn a_missing_file_is_refused_and_a_present_one_is_not() {
        let t = base();
        let c = cfg("atoms: { ok: { prompt: steps/w.md }, bad: { prompt: steps/nope.md } }\n");
        let ps = problems(&c, t.path());
        assert_eq!(ps.len(), 1, "{ps:?}");
        assert_eq!(ps[0].path, "atoms.bad.prompt");
        assert!(ps[0].message.contains("cannot read `steps/nope.md`"), "{}", ps[0].message);
    }

    /// An atom's file overrides the defaults' INLINE role text — the pair inherits as a pair.
    #[test]
    fn an_atom_role_file_replaces_the_defaults_inline_role() {
        let c = cfg("defaults: { role_prompt: inline }\natoms: { a: { role_prompt: role.md }, b: {} }\n");
        let a = c.resolve_atom("a").unwrap();
        assert_eq!((a.role_prompt.as_deref(), a.role_prompt_file.as_deref()), (None, Some("role.md")));
        let b = c.resolve_atom("b").unwrap();
        assert_eq!((b.role_prompt.as_deref(), b.role_prompt_file.as_deref()), (Some("inline"), None));
    }

    /// The loaded atom is the inline atom: same `role_prompt` and `prompt` text, so the brief built
    /// from it is the same — and each file read is listed with its hash.
    #[test]
    fn a_loaded_atom_equals_the_inline_form() {
        let t = base();
        let inline = cfg("atoms: { w: { role_prompt: \"you are a tester\\n\", prompt: \"do the work\\n\" } }\n");
        let filed = cfg("atoms: { w: { role_prompt: role.md, prompt: steps/w.md } }\n");
        let (loaded, files) = load(t.path(), &filed.resolve_atom("w").unwrap()).unwrap();
        let want = inline.resolve_atom("w").unwrap();
        assert_eq!((loaded.role_prompt, loaded.prompt), (want.role_prompt, want.prompt));
        assert_eq!(files.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["role_prompt", "prompt"]);
        assert_eq!(files[1].sha256, crate::protect::sha256::hex(b"do the work\n"));
    }

    #[test]
    fn an_inline_only_atom_loads_unchanged_and_reads_nothing() {
        let t = base();
        let step = cfg("atoms: { w: { prompt: x } }\n").resolve_atom("w").unwrap();
        let (loaded, files) = load(t.path(), &step).unwrap();
        assert_eq!(loaded.prompt.as_deref(), Some("x"));
        assert!(files.is_empty());
    }

    /// Read at session start: an edit between two loads is picked up, and the ledger shows a new hash.
    #[test]
    fn an_edited_file_applies_next_load_and_records_a_new_hash() {
        let t = base();
        let step = cfg("atoms: { w: { prompt: steps/w.md } }\n").resolve_atom("w").unwrap();
        let (_, first) = load(t.path(), &step).unwrap();
        record(t.path(), 1, "w", &first).unwrap();
        std::fs::write(t.path().join("steps/w.md"), "do it differently\n").unwrap();
        let (second_step, second) = load(t.path(), &step).unwrap();
        record(t.path(), 2, "w", &second).unwrap();
        assert_eq!(second_step.prompt.as_deref(), Some("do it differently\n"));
        let rows = read_ledger(t.path());
        assert_eq!(rows.iter().map(|r| r.session).collect::<Vec<_>>(), [1, 2]);
        assert_ne!(rows[0].files[0].sha256, rows[1].files[0].sha256);
    }

    #[test]
    fn a_prompt_file_that_is_not_utf8_is_an_error() {
        let t = base();
        std::fs::write(t.path().join("bin.md"), [0xff, 0xfe, 0x00]).unwrap();
        let step = cfg("atoms: { w: { prompt: bin.md } }\n").resolve_atom("w").unwrap();
        let err = load(t.path(), &step).unwrap_err();
        assert!(format!("{err:#}").contains("not UTF-8"), "{err:#}");
    }

    #[test]
    fn a_file_gone_at_session_start_is_an_error_and_nothing_records_nothing() {
        let t = base();
        let step = cfg("atoms: { w: { prompt: steps/gone.md } }\n").resolve_atom("w").unwrap();
        assert!(load(t.path(), &step).is_err());
        record(t.path(), 1, "w", &[]).unwrap();
        assert!(!crate::paths::prompts_jsonl(t.path()).exists());
    }
}
