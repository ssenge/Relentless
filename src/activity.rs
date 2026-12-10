//! The activity record: what each worker did, one JSON line per tool call or message, in
//! `rlt/private/activity.jsonl` ([`crate::paths::activity_jsonl`]).
//!
//! It feeds a view of a run (a map of the files an agent reads and writes, what it is doing now) and a replay of a
//! finished one. The stream a worker's agent prints is shown live and then gone; this keeps it. The wire format is
//! the backend's ([`crate::backend::claude_activity`]); here the paths are made project-relative (a path outside the
//! project is dropped, so the record never names a file the project doesn't hold), a shell command is searched for
//! the paths it touches, and anything that looks like a credential is masked before it is stored.

use crate::backend::claude_activity::RawActivity;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

/// The most paths one shell command is credited with.
const MAX_PATHS: usize = 8;

/// One recorded line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    /// when it was read off the stream, in milliseconds since the epoch
    pub ts_ms: u64,
    /// the agent's session id (or the loop's session number, until the agent names one)
    pub session: String,
    /// the step that was running, as the dashboard names it; empty off-cycle
    pub step: String,
    /// the agent's name (`claude`, `codex`, …)
    pub agent: String,
    /// `read`, `edit`, `write`, `run`, `search`, `tool`, `think` or `result`
    pub kind: String,
    /// the project-relative files or folders it touched
    pub paths: Vec<String>,
    /// the lines a read covers, first and last
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lines: Option<[u64; 2]>,
    /// a readable one-liner
    pub label: String,
    /// a message's text, a command, a search pattern, a result
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub text: String,
    /// the new text of an edit or a write
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub snippet: String,
    /// output tokens the message used (on its first item only)
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tokens: Option<u64>,
}

/// Writes one project's activity record for one agent.
pub struct Recorder {
    file: PathBuf,
    roots: Vec<PathBuf>,
    agent: String,
}

impl Recorder {
    /// A recorder for the project at `dir`, for `agent`.
    pub fn new(dir: &Path, agent: &str) -> Self {
        let mut roots = vec![dir.to_path_buf()];
        if let Ok(real) = dir.canonicalize() {
            if real != dir {
                roots.push(real);
            }
        }
        Recorder { file: crate::paths::activity_jsonl(dir), roots, agent: agent.to_string() }
    }

    /// Store one thing the agent did. A failure to write is ignored: the record must never stop a run.
    pub fn record(&self, raw: &RawActivity, step: &str, fallback_session: &str, now_ms: u64) {
        let a = self.build(raw, step, fallback_session, now_ms);
        append(&self.file, &a);
    }

    /// The stored form of `raw`.
    pub fn build(&self, raw: &RawActivity, step: &str, fallback_session: &str, now_ms: u64) -> Activity {
        let paths = match raw.kind {
            "run" => bash_paths(&raw.command, &self.roots),
            "think" | "result" | "tool" => vec![],
            _ => self.relative(&raw.path).into_iter().collect(),
        };
        let text = if raw.kind == "run" { raw.command.as_str() } else { raw.text.as_str() };
        Activity {
            ts_ms: now_ms,
            session: raw.session.clone().unwrap_or_else(|| fallback_session.to_string()),
            step: step.to_string(),
            agent: self.agent.clone(),
            kind: raw.kind.to_string(),
            paths,
            lines: raw.lines.map(|(a, b)| [a, b]),
            label: redact(&raw.label),
            text: redact(text),
            snippet: redact(&raw.snippet),
            tokens: raw.tokens,
        }
    }

    /// `path` relative to the project, or `None` for one outside it (or none).
    fn relative(&self, path: &str) -> Option<String> {
        relative_to(&self.roots, &self.roots[0], path)
    }
}

/// Append one line. An O_APPEND write of one short line is atomic enough for a reader following the file.
fn append(file: &Path, a: &Activity) {
    use std::io::Write;
    let Ok(mut line) = serde_json::to_string(a) else { return };
    line.push('\n');
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// `path` (absolute or relative to `cwd`) as a path relative to one of the project `roots`, `None` when outside.
fn relative_to(roots: &[PathBuf], cwd: &Path, path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let joined = if Path::new(path).is_absolute() { PathBuf::from(path) } else { cwd.join(path) };
    let clean = lexical(&joined);
    roots.iter().find_map(|r| clean.strip_prefix(lexical(r)).ok()).map(|rel| rel.to_string_lossy().into_owned())
}

/// `p` with `.` and `..` resolved by name, not by the file system.
fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The project paths a shell command touches: every word that looks like a file or a folder, resolved against the
/// folder a leading `cd` moved to. Words with a variable, a glob or a flag are skipped; the command is not run.
pub fn bash_paths(command: &str, roots: &[PathBuf]) -> Vec<String> {
    let mut cwd = roots[0].clone();
    let mut found: Vec<String> = vec![];
    for segment in command.split(['\n', ';', '&', '|']) {
        let words: Vec<&str> = segment.split_whitespace().collect();
        if words.first() == Some(&"cd") {
            if let Some(target) = words.get(1).map(|w| unquote(w)).filter(|w| plain(w)) {
                if let Some(rel) = relative_to(roots, &cwd, &target) {
                    cwd = roots[0].join(rel);
                }
            }
            continue;
        }
        for w in words.iter().map(|w| unquote(w)).filter(|w| looks_like_path(w)) {
            if let Some(rel) = relative_to(roots, &cwd, &w).filter(|r| !r.is_empty()) {
                if !found.contains(&rel) && found.len() < MAX_PATHS {
                    found.push(rel);
                }
            }
        }
    }
    found
}

/// A word without its surrounding quotes.
fn unquote(w: &str) -> String {
    w.trim_matches(|c| c == '"' || c == '\'' || c == '`').to_string()
}

/// No variable, glob, command substitution or flag in it.
fn plain(w: &str) -> bool {
    !w.is_empty() && !w.starts_with('-') && !w.contains(['$', '*', '?', '(', ')', '{', '}', '<', '>', '~', '=', ':']) && !w.contains("://")
}

/// A plain word with a `/` in it, or a name with an extension (`Form.vb`).
fn looks_like_path(w: &str) -> bool {
    if !plain(w) {
        return false;
    }
    if w.contains('/') {
        return true;
    }
    match w.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty() && (1..=6).contains(&ext.len()) && ext.starts_with(|c: char| c.is_ascii_alphabetic()) && ext.chars().all(|c| c.is_ascii_alphanumeric())
        }
        None => false,
    }
}

/// `s` with the value of anything that looks like a credential masked: `name=value` and `name: value` where the name
/// holds token, secret, password, api key or authorization, and `Bearer <value>`.
pub fn redact(s: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r#"(?i)(authorization\s*[=:]\s*)([^'"\n]+)|([A-Za-z0-9_-]*(?:token|secret|passw(?:or)?d|api[_-]?key)[A-Za-z0-9_-]*\s*[=:]\s*)("[^"]*"|'[^']*'|\S+)|(bearer\s+)(\S+)"#)
            .expect("the redaction pattern compiles")
    });
    re.replace_all(s, |c: &regex::Captures| {
        let head = c.get(1).or_else(|| c.get(3)).or_else(|| c.get(5)).map_or("", |m| m.as_str());
        format!("{head}***")
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(root: &Path) -> Recorder {
        Recorder::new(root, "claude")
    }

    fn raw(kind: &'static str, path: &str) -> RawActivity {
        RawActivity { kind, path: path.into(), label: "l".into(), ..Default::default() }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rlt-activity-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(crate::paths::private_dir(&d)).unwrap();
        d
    }

    #[test]
    fn a_path_inside_the_project_is_made_relative_and_one_outside_is_dropped() {
        let r = rec(Path::new("/p/proj"));
        assert_eq!(r.build(&raw("read", "/p/proj/a/B.vb"), "s", "1", 5).paths, ["a/B.vb"]);
        assert_eq!(r.build(&raw("edit", "a/../c/d.ts"), "s", "1", 5).paths, ["c/d.ts"]);
        assert!(r.build(&raw("read", "/etc/passwd"), "s", "1", 5).paths.is_empty());
        assert!(r.build(&raw("read", "../other/x"), "s", "1", 5).paths.is_empty());
        assert!(r.build(&raw("read", ""), "s", "1", 5).paths.is_empty());
    }

    #[test]
    fn a_symlinked_project_root_still_matches() {
        let real = tmp("real");
        let link = std::env::temp_dir().join(format!("rlt-activity-{}-link", std::process::id()));
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let r = rec(&link);
        let inside = real.canonicalize().unwrap().join("x/y.rs");
        assert_eq!(r.build(&raw("write", inside.to_str().unwrap()), "", "1", 0).paths, ["x/y.rs"]);
        let _ = std::fs::remove_file(&link);
    }

    #[test]
    fn a_shell_command_is_credited_with_the_paths_it_names() {
        let roots = vec![PathBuf::from("/p")];
        assert_eq!(bash_paths("cat legacy/Form.vb && grep -n x src/a.rs", &roots), ["legacy/Form.vb", "src/a.rs"]);
        assert_eq!(bash_paths("cd /p/modernized/app && npm test && cat package.json", &roots), ["modernized/app/package.json"]);
        assert_eq!(bash_paths("cd sub; ls ../legacy/x.cs", &roots), ["legacy/x.cs"]);
    }

    #[test]
    fn flags_variables_globs_urls_and_outside_paths_are_not_paths() {
        let roots = vec![PathBuf::from("/p")];
        assert!(bash_paths("curl https://a.b/c.txt -o $OUT --path=/p/x.rs 'a*.rs' /etc/hosts 1.5 -v", &roots).is_empty());
    }

    #[test]
    fn a_command_has_at_most_eight_paths_each_once() {
        let roots = vec![PathBuf::from("/p")];
        let cmd = (0..20).map(|i| format!("a/f{}.rs a/f{}.rs", i, i)).collect::<Vec<_>>().join(" ");
        let got = bash_paths(&cmd, &roots);
        assert_eq!(got.len(), MAX_PATHS);
        assert_eq!(got.iter().collect::<std::collections::HashSet<_>>().len(), MAX_PATHS);
    }

    #[test]
    fn credentials_are_masked() {
        assert_eq!(redact("export API_TOKEN=abc123 && run"), "export API_TOKEN=*** && run");
        assert_eq!(redact(r#"password: "hunter 2" ok"#), r#"password: *** ok"#);
        assert_eq!(redact("curl -H 'Authorization: Basic xyz' u"), "curl -H 'Authorization: ***' u");
        assert_eq!(redact("Bearer eyJhbGci.x"), "Bearer ***");
        assert_eq!(redact("the password policy applies"), "the password policy applies");
    }

    #[test]
    fn a_run_stores_its_command_and_the_session_falls_back() {
        let r = rec(Path::new("/p"));
        let run = RawActivity { kind: "run", command: "cat legacy/a.vb".into(), label: "Reads".into(), ..Default::default() };
        let a = r.build(&run, "build", "7", 99);
        assert_eq!((a.kind.as_str(), a.text.as_str(), a.session.as_str(), a.step.as_str(), a.ts_ms), ("run", "cat legacy/a.vb", "7", "build", 99));
        assert_eq!(a.paths, ["legacy/a.vb"]);
        let named = RawActivity { session: Some("abc".into()), ..raw("think", "") };
        assert_eq!(r.build(&named, "", "7", 0).session, "abc");
    }

    #[test]
    fn records_are_appended_as_json_lines() {
        let d = tmp("append");
        let r = rec(&d);
        r.record(&raw("read", &format!("{}/a.rs", d.display())), "s1", "1", 10);
        r.record(&RawActivity { lines: Some((3, 9)), ..raw("read", "b.rs") }, "s1", "1", 11);
        let text = std::fs::read_to_string(crate::paths::activity_jsonl(&d)).unwrap();
        let rows: Vec<Activity> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!((rows.len(), rows[0].paths.clone(), rows[1].lines), (2, vec!["a.rs".to_string()], Some([3, 9])));
        let _ = std::fs::remove_dir_all(&d);
    }
}
