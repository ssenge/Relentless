//! A worker's tool calls and words reach `rlt/private/activity.jsonl`, as the stream reader reads them off the
//! agent's stdout: a fake `claude` prints stream-json lines (a message, a read, a shell command, the result), a
//! real driver atom runs it, and the record is read back.

mod common;

use common::Bounded;
use relentless::prelude::*;
use relentless::driver::Atom;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// A shared `bin/` with the fake `claude`, and a throwaway `HOME`; set once (see tests/driver_api.rs for why).
static ENV: LazyLock<PathBuf> = LazyLock::new(|| {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("rlt-activity-env-{}", std::process::id()));
    let (bin, home) = (root.join("bin"), root.join("home"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let claude = bin.join("claude");
    std::fs::write(
        &claude,
        r#"#!/bin/sh
for a in "$@"; do [ "$a" = --version ] && { echo "fake-claude 0.0.0"; exit 0; }; done
P=$(pwd)
printf '%s\n' '{"type":"assistant","session_id":"sess-9","message":{"usage":{"output_tokens":7},"content":[{"type":"text","text":"I will read the form"}]}}'
printf '%s\n' '{"type":"assistant","session_id":"sess-9","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"'$P'/legacy/Form.vb","offset":10,"limit":5}}]}}'
printf '%s\n' '{"type":"assistant","session_id":"sess-9","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"cd legacy && cat Form.vb Other.vb; export API_TOKEN=hunter2"}}]}}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"sess-9","usage":{"output_tokens":1},"total_cost_usd":0.01}'
exit 0
"#,
    )
    .unwrap();
    let mut perms = std::fs::metadata(&claude).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&claude, perms).unwrap();
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    std::env::set_var("HOME", &home);
    root
});

/// A clean git repo on `main` with one empty commit.
fn project() -> tempfile::TempDir {
    LazyLock::force(&ENV);
    let tmp = tempfile::tempdir().unwrap();
    let g = |args: &[&str]| Command::new("git").args(args).current_dir(tmp.path()).output_bounded().unwrap();
    g(&["init", "-q", "-b", "main"]);
    g(&["config", "user.email", "t@t"]);
    g(&["config", "user.name", "t"]);
    g(&["commit", "-q", "--allow-empty", "-m", "rlt baseline"]);
    tmp
}

fn rows(dir: &Path) -> Vec<relentless::activity::Activity> {
    let text = std::fs::read_to_string(relentless::paths::activity_jsonl(dir)).expect("activity.jsonl exists");
    text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn an_atom_leaves_what_the_worker_did_in_the_activity_record() {
    let tmp = project();
    let dir = tmp.path();
    Relentless::open(dir).unwrap().run(&Atom::new("implement").model("fake").prompt("do a chunk")).unwrap();

    let got = rows(dir);
    let kinds: Vec<&str> = got.iter().map(|a| a.kind.as_str()).collect();
    assert_eq!(kinds, ["think", "read", "run", "result"], "{got:#?}");
    assert!(got.iter().all(|a| a.session == "sess-9" && a.agent == "claude"), "{got:#?}");
    assert!(got.iter().all(|a| a.ts_ms > 1_700_000_000_000), "{got:#?}");
    assert_eq!((got[0].text.as_str(), got[0].tokens), ("I will read the form", Some(7)));
    assert_eq!((got[1].paths.clone(), got[1].lines), (vec!["legacy/Form.vb".to_string()], Some([10, 14])));
    assert_eq!(got[2].paths, ["legacy/Form.vb", "legacy/Other.vb"]);
    assert!(got[2].text.contains("API_TOKEN=***") && !got[2].text.contains("hunter2"), "{:?}", got[2].text);
}
