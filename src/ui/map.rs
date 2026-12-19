//! The map page's data (`rlt serve`): what the workers did (`GET /api/activity`) and the two code graphs a run reads
//! and writes (`GET /api/map`), from the process file's `ui.map`.
//!
//! A graph is built by Graphify (AST only, offline) from a COPY of the side's files in `rlt/state/map/<side>/src/`:
//! Graphify writes beside what it reads, and must never write into the project's own folders. It builds in a thread
//! of its own, because the server answers one request at a time; a poll gets the last graph and `building: true`
//! until the new one is there. Without `graphify` on the PATH, or when it fails, a graph of the file tree stands in
//! (`engine: "tree"`), so the page still works.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::workflow::process::format::Process;
use crate::workflow::process::{number::number, template};

/// The most events one `/api/activity` answer carries.
const PAGE: usize = 2000;
/// The largest file, and the most files, a side's graph is built from.
const MAX_FILE: u64 = 512 * 1024;
const MAX_FILES: usize = 6000;
/// A rebuilt graph is not asked for again within this long: the right side changes with every write.
const MIN_GAP: Duration = Duration::from_secs(20);
/// Folders no graph looks into.
const SKIP: [&str; 10] = [".git", "node_modules", "target", "bin", "obj", "dist", "build", ".venv", "__pycache__", "graphify-out"];

/// The `ui.map` of a process, its folders filled in.
#[derive(Debug)]
pub struct Resolved {
    pub before: Vec<String>,
    pub after: Vec<String>,
    pub before_name: Option<String>,
    pub after_name: Option<String>,
    pub trace: Option<String>,
    pub peek: bool,
    pub home: PathBuf,
}

/// The process file's `ui.map`, or `None` where it declares none.
pub fn resolve(file: &Path, project: &Path) -> Result<Option<Resolved>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let process = Process::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let Some(map) = process.ui.as_ref().and_then(|u| u.map.clone()) else { return Ok(None) };
    let home = file.parent().unwrap_or(Path::new(".")).to_path_buf();
    let vars = template::variables(&process, &number(&process), &home, &project.display().to_string())?;
    let fill = |l: &[String]| l.iter().map(|s| template::render(s, &vars)).collect::<Result<Vec<_>, _>>();
    Ok(Some(Resolved { before: fill(&map.before)?, after: fill(&map.after)?, before_name: map.before_name, after_name: map.after_name, trace: map.trace, peek: map.peek, home }))
}

// ---- activity ----

/// The events of `rlt/private/activity.jsonl` from byte `after` on: `{events, next, reset}`. A partly written last line
/// waits for the next call; a file shorter than `after` (a new run) starts over, saying so in `reset`.
pub fn activity(project: &Path, after: u64) -> Value {
    let file = crate::paths::activity_jsonl(project);
    let Ok(bytes) = std::fs::read(&file) else { return json!({"events": [], "next": 0, "reset": after > 0}) };
    let reset = after > bytes.len() as u64;
    let start = if reset { 0 } else { after as usize };
    let mut events = Vec::new();
    let mut next = start;
    for line in bytes[start..].split_inclusive(|b| *b == b'\n') {
        if line.last() != Some(&b'\n') || events.len() >= PAGE {
            break;
        }
        next += line.len();
        if let Ok(v) = serde_json::from_slice::<Value>(line) {
            events.push(v);
        }
    }
    json!({"events": events, "next": next, "reset": reset})
}

// ---- the code beside the graphs ----

/// The most lines `file` returns.
const PEEK_LINES: usize = 80;

/// Lines `from`..=`to` (1-based; at most 80) of `path`, which must be a file of a side's folders and may not be a link
/// out of them: `{path, from, lines}`. Refused where the process hides the code (`peek: false`).
pub fn file(project: &Path, spec: &Resolved, path: &str, from: usize, to: usize) -> Result<Value, (u16, String)> {
    if !spec.peek {
        return Err((403, "the process shows no code (ui.map.peek is false)".into()));
    }
    let real = project.join(path).canonicalize().map_err(|_| (404, format!("no file {path}")))?;
    let inside = spec.before.iter().chain(&spec.after).filter_map(|f| project.join(f).canonicalize().ok()).any(|f| real.starts_with(f));
    if path.contains("..") || !inside || !real.is_file() {
        return Err((404, format!("no file {path} on the map")));
    }
    let text = std::fs::read(&real).map_err(|e| (500, e.to_string()))?;
    let from = from.max(1);
    let lines: Vec<String> = String::from_utf8_lossy(&text).lines().skip(from - 1).take(to.saturating_sub(from).saturating_add(1).min(PEEK_LINES)).map(str::to_string).collect();
    Ok(json!({"path": path, "from": from, "lines": lines}))
}

// ---- graphs ----

/// One side's files: project-relative path, size, modification time.
struct Found {
    rel: String,
    size: u64,
    mtime: u64,
}

/// What a side's graph was last built from, and what it was.
#[derive(Default)]
struct Slot {
    key: String,
    graph: Option<Value>,
    building: bool,
    built: Option<Instant>,
}

fn slots() -> &'static Mutex<HashMap<String, Slot>> {
    static SLOTS: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    SLOTS.get_or_init(Default::default)
}

/// `{configured, peek, names, before, after, trace, trace_error?}`: each side `{building, graph}`.
pub fn map(project: &Path, spec: &Resolved) -> Value {
    let mut out = json!({"configured": true, "peek": spec.peek, "names": {"before": spec.before_name, "after": spec.after_name}});
    for (side, folders) in [("before", &spec.before), ("after", &spec.after)] {
        out[side] = side_graph(project, side, folders);
    }
    match spec.trace.as_deref().map(|c| trace(project, &spec.home, c)) {
        Some(Ok(pairs)) => out["trace"] = pairs,
        Some(Err(e)) => {
            out["trace"] = json!([]);
            out["trace_error"] = json!(e);
        }
        None => out["trace"] = json!([]),
    }
    out
}

/// One side's graph: the cached one when the files are as they were, else (in a thread) a new one.
fn side_graph(project: &Path, side: &str, folders: &[String]) -> Value {
    let files = scan(project, folders);
    let key = fingerprint(&files);
    let id = format!("{}|{side}", project.display());
    let mut all = slots().lock().unwrap_or_else(|e| e.into_inner());
    let slot = all.entry(id).or_default();
    let fresh = slot.key == key && slot.graph.is_some();
    let gap_ok = slot.built.is_none_or(|t| t.elapsed() >= MIN_GAP);
    if !fresh && !slot.building && gap_ok {
        slot.building = true;
        let (project, side, id_key) = (project.to_path_buf(), side.to_string(), key.clone());
        let slot_id = format!("{}|{side}", project.display());
        std::thread::spawn(move || {
            let graph = build(&project, &side, &files);
            let mut all = slots().lock().unwrap_or_else(|e| e.into_inner());
            let slot = all.entry(slot_id).or_default();
            *slot = Slot { key: id_key, graph: Some(graph), building: false, built: Some(Instant::now()) };
        });
    }
    json!({"building": slot.building, "graph": slot.graph})
}

/// The files of `folders` a graph is built from, in order.
fn scan(project: &Path, folders: &[String]) -> Vec<Found> {
    let mut out = Vec::new();
    for folder in folders.iter().filter(|f| !f.contains("..")) {
        walk(project, &project.join(folder), &mut out);
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out.dedup_by(|a, b| a.rel == b.rel);
    out
}

fn walk(project: &Path, dir: &Path, out: &mut Vec<Found>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
                walk(project, &path, out);
            }
        } else if meta.is_file() && meta.len() <= MAX_FILE && out.len() < MAX_FILES {
            let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            if let Ok(rel) = path.strip_prefix(project) {
                out.push(Found { rel: rel.to_string_lossy().into_owned(), size: meta.len(), mtime });
            }
        }
    }
}

/// A hash of what the files are: names, sizes, times.
fn fingerprint(files: &[Found]) -> String {
    let mut h = Sha256::new();
    for f in files {
        h.update(format!("{}\0{}\0{}\n", f.rel, f.size, f.mtime));
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The graph of `files`: Graphify's, else the file tree's.
fn build(project: &Path, side: &str, files: &[Found]) -> Value {
    let root = crate::paths::rlt_dir(project).join("map").join(side).join("src");
    match graphify(project, &root, files) {
        Ok(g) => g,
        Err(why) => {
            let mut g = tree(files);
            g["note"] = json!(why);
            g
        }
    }
}

/// Copy `files` to `root` and read Graphify's AST graph of the copy.
fn graphify(project: &Path, root: &Path, files: &[Found]) -> Result<Value, String> {
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    for f in files {
        let to = root.join(&f.rel);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::copy(project.join(&f.rel), &to).map_err(|e| e.to_string())?;
    }
    let mut cmd = Command::new("graphify");
    cmd.arg("update").arg(root).current_dir(root);
    // AST only: nothing of the code may go to a model, so no key for one is passed on
    for key in ["GEMINI_API_KEY", "GOOGLE_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"] {
        cmd.env_remove(key);
    }
    let out = crate::os::proc::run_with_input(cmd, b"", 300).map_err(|e| format!("graphify: {e}"))?;
    if !out.success {
        return Err(format!("graphify failed: {}", String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or_default()));
    }
    let text = std::fs::read_to_string(root.join("graphify-out").join("graph.json")).map_err(|e| format!("graphify left no graph: {e}"))?;
    reduce(&serde_json::from_str(&text).map_err(|e| format!("graphify's graph is not JSON: {e}"))?)
}

/// Graphify's node-link graph as the page's: `{engine, nodes: [{id, label, file, line, kind, community, group}], edges}`.
pub fn reduce(g: &Value) -> Result<Value, String> {
    let nodes: Vec<Value> = g["nodes"].as_array().ok_or("graphify's graph has no nodes")?.iter().map(|n| {
        let line = n["source_location"].as_str().and_then(|s| s.trim_start_matches('L').split(['-', ':']).next()?.parse::<u64>().ok());
        json!({"id": n["id"], "label": n["label"], "file": n["source_file"], "line": line,
               "kind": n["metadata"]["kind"].as_str().unwrap_or("symbol"),
               "community": n["community"], "group": n["community_name"]})
    }).collect();
    let mut seen = std::collections::HashSet::new();
    let edges: Vec<Value> = g["links"].as_array().into_iter().flatten()
        .filter(|e| seen.insert((e["source"].to_string(), e["target"].to_string(), e["relation"].to_string())))
        .take(20_000).map(|e| json!({"source": e["source"], "target": e["target"], "relation": e["relation"]})).collect();
    Ok(json!({"engine": "graphify", "nodes": nodes, "edges": edges}))
}

/// The file tree as a graph: a node per folder and file, `contains` edges; a community per top two folders.
fn tree(files: &[Found]) -> Value {
    let mut nodes: BTreeMap<String, Value> = BTreeMap::new();
    let mut edges = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    for f in files {
        let parts: Vec<&str> = f.rel.split('/').collect();
        let group = parts.iter().take(2.min(parts.len().saturating_sub(1))).copied().collect::<Vec<_>>().join("/");
        let community = groups.iter().position(|g| *g == group).unwrap_or_else(|| {
            groups.push(group.clone());
            groups.len() - 1
        });
        for i in 0..parts.len() {
            let id = parts[..=i].join("/");
            if !nodes.contains_key(&id) {
                let is_file = i + 1 == parts.len();
                nodes.insert(id.clone(), json!({"id": id, "label": parts[i], "file": if is_file { json!(f.rel) } else { Value::Null },
                                                 "line": null, "kind": if is_file { "file" } else { "folder" }, "community": community, "group": group}));
                if i > 0 {
                    edges.push(json!({"source": parts[..i].join("/"), "target": id, "relation": "contains"}));
                }
            }
        }
    }
    json!({"engine": "tree", "nodes": nodes.into_values().collect::<Vec<_>>(), "edges": edges})
}

// ---- trace ----

/// When a trace was last asked for, and what it said.
type Traced = (Instant, Result<Value, String>);

/// The trace command's pairs, run in the project; the last result stands for 20 s.
fn trace(project: &Path, home: &Path, command: &str) -> Result<Value, String> {
    static LAST: OnceLock<Mutex<HashMap<String, Traced>>> = OnceLock::new();
    let cache = LAST.get_or_init(Default::default);
    let id = project.display().to_string();
    if let Some((at, got)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
        if at.elapsed() < MIN_GAP {
            return got.clone();
        }
    }
    let got = run_trace(project, home, command);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(id, (Instant::now(), got.clone()));
    got
}

fn run_trace(project: &Path, home: &Path, command: &str) -> Result<Value, String> {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(format!("{} \"$0\"", crate::workflow::process::exec::absolutize_in(home, command))).arg(project).current_dir(project);
    let out = crate::os::proc::run_with_input(cmd, b"", 60)?;
    if !out.success {
        return Err(format!("`{command}` failed: {}", String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or_default()));
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("`{command}` printed no JSON: {e}"))?;
    v.is_array().then_some(v).ok_or_else(|| format!("`{command}` printed no list of pairs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(rel: &str) -> Found {
        Found { rel: rel.into(), size: 1, mtime: 1 }
    }

    #[test]
    fn activity_is_read_from_an_offset_and_a_half_line_waits() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(crate::paths::private_dir(d.path())).unwrap();
        let file = crate::paths::activity_jsonl(d.path());
        assert_eq!(activity(d.path(), 0)["events"], json!([]));
        std::fs::write(&file, "{\"a\":1}\n{\"a\":2}\n{\"a\":").unwrap();
        let first = activity(d.path(), 0);
        assert_eq!((first["events"].as_array().unwrap().len(), first["next"].as_u64()), (2, Some(16)));
        std::fs::write(&file, "{\"a\":1}\n{\"a\":2}\n{\"a\":3}\nnot json\n").unwrap();
        let more = activity(d.path(), 16);
        assert_eq!((more["events"].clone(), more["reset"].clone()), (json!([{"a": 3}]), json!(false)));
        let over = activity(d.path(), 9999);
        assert_eq!((over["reset"].clone(), over["events"].as_array().unwrap().len()), (json!(true), 3));
    }

    #[test]
    fn a_scan_skips_what_no_graph_wants() {
        let d = tempfile::tempdir().unwrap();
        for f in ["legacy/a.vb", "legacy/sub/b.vb", "legacy/node_modules/x.js", "legacy/.git/c", "legacy/graphify-out/g.json"] {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        std::fs::write(d.path().join("legacy/big.bin"), vec![0u8; (MAX_FILE + 1) as usize]).unwrap();
        let rels: Vec<String> = scan(d.path(), &["legacy".into(), "../escape".into()]).into_iter().map(|f| f.rel).collect();
        assert_eq!(rels, ["legacy/a.vb", "legacy/sub/b.vb"]);
    }

    #[test]
    fn the_fingerprint_follows_the_files() {
        let a = [found("x/a.rs"), found("x/b.rs")];
        let changed = [found("x/a.rs"), Found { mtime: 2, ..found("x/b.rs") }];
        assert_eq!(fingerprint(&a), fingerprint(&[found("x/a.rs"), found("x/b.rs")]));
        assert_ne!(fingerprint(&a), fingerprint(&changed));
        assert_ne!(fingerprint(&a), fingerprint(&[]));
    }

    #[test]
    fn the_file_tree_is_a_graph_with_a_community_per_top_folders() {
        let g = tree(&[found("legacy/ui/a.vb"), found("legacy/ui/b.vb"), found("legacy/db/c.vb"), found("README.md")]);
        assert_eq!(g["engine"], "tree");
        let nodes = g["nodes"].as_array().unwrap();
        let file = nodes.iter().find(|n| n["id"] == "legacy/ui/a.vb").unwrap();
        assert_eq!((file["kind"].clone(), file["file"].clone()), (json!("file"), json!("legacy/ui/a.vb")));
        let (a, b, c) = (file["community"].clone(), nodes.iter().find(|n| n["id"] == "legacy/ui/b.vb").unwrap()["community"].clone(),
                         nodes.iter().find(|n| n["id"] == "legacy/db/c.vb").unwrap()["community"].clone());
        assert_eq!((a == b, a == c), (true, false));
        assert!(g["edges"].as_array().unwrap().iter().any(|e| e["source"] == "legacy/ui" && e["target"] == "legacy/ui/a.vb"));
    }

    #[test]
    fn graphifys_graph_is_reduced_to_what_the_page_draws() {
        let g = json!({"nodes": [
            {"id": "n1", "label": "Form", "source_file": "legacy/Form.vb", "source_location": "L15", "metadata": {"kind": "class"}, "community": 3, "community_name": "Form", "other": 1},
            {"id": "n2", "label": "Go()", "source_file": "legacy/Form.vb", "metadata": {}, "community": 3, "community_name": "Form"}],
            "links": [{"source": "n1", "target": "n2", "relation": "contains", "confidence": 1},
                      {"source": "n1", "target": "n2", "relation": "contains"}, {"source": "n2", "target": "n1", "relation": "calls"}]});
        let r = reduce(&g).unwrap();
        assert_eq!(r["engine"], "graphify");
        assert_eq!(r["nodes"][0], json!({"id": "n1", "label": "Form", "file": "legacy/Form.vb", "line": 15, "kind": "class", "community": 3, "group": "Form"}));
        assert_eq!((r["nodes"][1]["kind"].clone(), r["nodes"][1]["line"].clone()), (json!("symbol"), Value::Null));
        assert_eq!(r["edges"].as_array().unwrap().len(), 2, "the duplicate edge goes");
        assert!(reduce(&json!({})).is_err());
    }

    #[test]
    fn the_map_section_is_filled_from_the_process_files_variables() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("p.yaml");
        std::fs::write(&file, "vars: { old: legacy, new: modernized }\n\
                               ui: { map: { before: [\"{{ old }}\"], after: [\"{{ new }}/app\"], trace: t.sh, peek: false } }\n\
                               workflow: { seq: [{ id: one, name: One, seq: [{ condition: { id: a, name: A } }] }] }\n").unwrap();
        let r = resolve(&file, d.path()).unwrap().unwrap();
        assert_eq!((r.before, r.after, r.trace.as_deref(), r.peek), (vec!["legacy".to_string()], vec!["modernized/app".to_string()], Some("t.sh"), false));
        std::fs::write(&file, "workflow: { seq: [{ id: one, name: One, seq: [{ condition: { id: a, name: A } }] }] }\n").unwrap();
        assert!(resolve(&file, d.path()).unwrap().is_none());
        std::fs::write(&file, "ui: { map: { before: [\"{{ nope }}\"] } }\n\
                               workflow: { seq: [{ id: one, name: One, seq: [{ condition: { id: a, name: A } }] }] }\n").unwrap();
        assert!(resolve(&file, d.path()).unwrap_err().contains("nope"));
    }

    #[test]
    fn a_file_is_read_by_lines_only_from_the_maps_folders() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("legacy")).unwrap();
        std::fs::create_dir_all(p.join("secret")).unwrap();
        std::fs::write(p.join("legacy/a.vb"), "one\ntwo\nthree\nfour\n").unwrap();
        std::fs::write(p.join("secret/k.txt"), "x").unwrap();
        std::os::unix::fs::symlink(p.join("secret/k.txt"), p.join("legacy/link.vb")).unwrap();
        let spec = Resolved { before: vec!["legacy".into()], after: vec![], before_name: None, after_name: None, trace: None, peek: true, home: p.to_path_buf() };
        let got = file(p, &spec, "legacy/a.vb", 2, 3).unwrap();
        assert_eq!((got["from"].clone(), got["lines"].clone()), (json!(2), json!(["two", "three"])));
        assert_eq!(file(p, &spec, "legacy/a.vb", 0, 1000).unwrap()["lines"].as_array().unwrap().len(), 4, "from 1, to the end");
        for bad in ["secret/k.txt", "legacy/link.vb", "legacy/../secret/k.txt", "legacy", "nope.vb"] {
            assert_eq!(file(p, &spec, bad, 1, 5).unwrap_err().0, 404, "{bad}");
        }
        assert_eq!(file(p, &Resolved { peek: false, ..spec }, "legacy/a.vb", 1, 5).unwrap_err().0, 403);
    }

    #[test]
    fn a_trace_is_a_list_of_pairs_and_a_failure_says_why() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("ok.sh"), "#!/bin/sh\necho '[{\"before\":\"a\",\"after\":\"b\"}]'\n").unwrap();
        std::fs::write(d.path().join("bad.sh"), "#!/bin/sh\necho '{}'\n").unwrap();
        std::fs::write(d.path().join("fail.sh"), "#!/bin/sh\necho oops >&2\nexit 3\n").unwrap();
        assert_eq!(run_trace(d.path(), d.path(), "sh ok.sh").unwrap(), json!([{"before": "a", "after": "b"}]));
        assert!(run_trace(d.path(), d.path(), "sh bad.sh").unwrap_err().contains("no list of pairs"));
        assert!(run_trace(d.path(), d.path(), "sh fail.sh").unwrap_err().contains("oops"));
    }
}
