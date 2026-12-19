//! The inline evaluator in the container tier, end to end: the real `rlt` drives an atom in a REAL container whose image holds a fake
//! `claude` (`tests/fixtures/container/inline-agent`) and a Linux build of `rlt`, so the Stop hook is the image's own `rlt inline-hook`: it
//! reads the spec through the bind mount, runs the project's evaluator in the container, and counts its block in the worker-writable
//! `rlt/state/`.
//!
//! Skipped LOUDLY without a container engine, or without `RLT_LINUX_RLT`: the path of a Linux build of `rlt` for the engine's
//! architecture (e.g. `cargo build --bin rlt` in a `rust:1-slim` container, glibc like the image's `debian:trixie-slim`).

mod common;

use assert_cmd::cargo::CommandCargoExt;
use common::Bounded;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write(dir: &Path, name: &str, content: &str) {
    let p = dir.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, content).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(args).current_dir(dir).output_bounded().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The test image: the fixture folder plus the Linux `rlt`, built under `target/` (visible to every engine).
fn image(linux_rlt: &Path) -> String {
    let ctx = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/rlt-inline-image-ctx-{}", std::process::id()));
    let _ = fs::remove_dir_all(&ctx);
    fs::create_dir_all(&ctx).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/container/inline-agent");
    for f in ["Dockerfile", "claude"] {
        fs::copy(fixture.join(f), ctx.join(f)).unwrap();
    }
    fs::copy(linux_rlt, ctx.join("rlt")).unwrap();
    let tag = "rlt-test-inline:1".to_string();
    let engine = relentless::isolation::container_engine().unwrap_or("docker");
    let out = Command::new(engine).args(["build", "-q", "-t", &tag]).arg(&ctx).output_bounded().unwrap();
    let _ = fs::remove_dir_all(&ctx);
    assert!(out.status.success(), "building the inline evaluator image: {}", String::from_utf8_lossy(&out.stderr));
    tag
}

/// An inline-evaluated atom in a container: `hello` and `notes` must both be met; the fake agent writes `hello.txt`, and `notes.txt` only when
/// the Stop hook blocks it with a reason.
fn project(root: &Path, img: &str) -> PathBuf {
    let d = root.join("proj");
    git(root, &["init", "-q", "-b", "main", d.to_str().unwrap()]);
    git(&d, &["config", "user.email", "t@t"]);
    git(&d, &["config", "user.name", "t"]);
    write(&d, ".gitignore", "rlt/state/\nrlt/private/\n");
    write(&d, "README", "x\n");
    write(&d, "rlt/evaluators/hello.sh", "#!/bin/sh\nif grep -qx hi hello.txt 2>/dev/null; then echo '{\"met\": true, \"rationale\": \"ok\"}'; else echo '{\"met\": false, \"rationale\": \"no hi\"}'; fi\n");
    write(&d, "rlt/evaluators/notes.sh", "#!/bin/sh\nif grep -qi pelican notes.txt 2>/dev/null; then echo '{\"met\": true, \"rationale\": \"ok\"}'; else echo '{\"met\": false, \"rationale\": \"write the word pelican into notes.txt\"}'; fi\n");
    for f in ["hello", "notes"] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(d.join(format!("rlt/evaluators/{f}.sh")), fs::Permissions::from_mode(0o755)).unwrap();
    }
    write(
        &d,
        "rlt/loop.yaml",
        &format!(
            "roles: {{ worker: {{ agent: claude, model: fake }}, ruler: {{ agent: claude, model: fake }} }}\n\
             defaults: {{ isolation: container, image: \"{img}\" }}\n\
             atoms: {{ worker: {{}} }}\n\
             abort_if: over_iterations\n\
             workflow: {{ until: hello AND notes, do: {{ seq: [worker] }} }}\n\
             summary: {{ enabled: false }}\n\
             evaluators: {{ notes: {{ inline: true }} }}\n"
        ),
    );
    write(&d, "rlt/state/STATE.md", "work\n");
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init"]);
    d
}

#[test]
fn a_container_atom_runs_the_stop_hook_with_the_images_rlt() {
    let Some(linux_rlt) = std::env::var_os("RLT_LINUX_RLT").map(PathBuf::from) else {
        eprintln!("SKIPPED: RLT_LINUX_RLT names no Linux build of rlt");
        return;
    };
    if !relentless::isolation::container_available() {
        eprintln!("SKIPPED: no container engine");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/rlt-ctr-inline-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let root = fs::canonicalize(&root).unwrap();
    let d = project(&root, &image(&linux_rlt));
    let mut c = Command::cargo_bin("rlt").unwrap();
    c.args(["run", "rlt/loop.yaml", "--max-sessions", "3"]).current_dir(&d).env("ANTHROPIC_API_KEY", "fake");
    let out = c.output_bounded().unwrap();
    let log = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let _ = fs::remove_dir_all(&root);
    assert_eq!(out.status.code(), Some(0), "{log}");
    assert!(log.contains("the inline evaluator sent the worker back to work: `notes` ×1"), "the hook blocked once, in the container:\n{log}");
    assert!(log.contains("Done after 1 session"), "the same session went on and finished:\n{log}");
}
