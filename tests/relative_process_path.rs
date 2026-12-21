//! `rlt run workflow/process.yaml <project>` with the workflow file named by a RELATIVE path: a script atom runs in the
//! project folder, so the path it resolves from the workflow file's folder must not stay relative to where rlt was started
//! (field report 2026-12-04: `env: workflow/../scripts/check_tools.py: No such file or directory`).

mod common;

use common::Bounded;
use std::fs;
use std::process::Command;

#[test]
fn a_script_step_of_a_workflow_file_named_by_a_relative_path_is_found() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::create_dir_all(d.join("workflow/process/scripts")).unwrap();
    fs::create_dir_all(d.join("project")).unwrap();
    fs::write(
        d.join("workflow/process.yaml"),
        "run: { history: reports/steps.jsonl }\n\
         workflow: { seq: [{ id: p, name: P, seq: [{ script: { id: s, name: S, run: scripts/s.sh } }] }] }\n",
    )
    .unwrap();
    // `scripts/s.sh` in `workflow/process/`, the folder of the file's name
    fs::write(d.join("workflow/process/scripts/s.sh"), "#!/bin/sh\necho '{\"met\": true, \"rationale\": \"ran\"}'\n").unwrap();
    let mut mode = fs::metadata(d.join("workflow/process/scripts/s.sh")).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
    fs::set_permissions(d.join("workflow/process/scripts/s.sh"), mode).unwrap();
    for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"], &["commit", "-q", "--allow-empty", "-m", "base"]] {
        let out = Command::new("git").args(args).current_dir(d.join("project")).output_bounded().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .args(["run", "workflow/process.yaml", "project"])
        .current_dir(d)
        .env("HOME", d.join(".home"))
        .output_bounded()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{said}");
    assert!(!said.contains("No such file or directory"), "{said}");
}
