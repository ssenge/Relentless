//! The profile of a workflow run (A-38 3.7): per atom where the time went, split into the worker's session, repair
//! sessions, the critic, checks, hooks, the repair and waits for a human; the models and tools an atom's sessions
//! used and the files it changed.

use std::path::Path;

use serde_json::{json, Value};

use super::report::{lines, Run, NOT_RESULTS};

/// Files listed per atom; the rest is counted.
const SHOWN: usize = 60;
/// What an atom's call is called in a substep.
const ROLE: [(&str, &str); 7] = [("agent", "do"), ("check", "check"), ("critic", "critique"), ("round", "round"), ("hooks", "hooks"),
                                 ("repair", "repair"), ("human", "human")];
/// A tool atom that did nothing in this run says so in its result.
const IDLE: [&str; 5] = ["not built yet", "doesn't apply", "don't apply", "not executed", "no test environment"];

fn num(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or(0.0)
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

/// The profile's data: the run's atoms with their segments and substeps, and its totals.
pub fn profile(run: &Run) -> Value {
    profile_with(run, None)
}

/// The profile, with the tool calls the sessions made when `log` (the driver's stdout log) is given.
pub fn profile_with(run: &Run, log: Option<&Path>) -> Value {
    let p = &run.project;
    let mut calls: Vec<Value> = std::fs::read_dir(p.join("rlt/private")).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|f| f.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("calls.") && n.ends_with(".jsonl")))
        .flat_map(|f| lines(&f)).chain(lines(&p.join("rlt/private/calls.jsonl"))).collect();
    calls.sort_by_key(|c| c["ts"].as_u64().unwrap_or(0));
    let record = &run.record;
    let start = calls.iter().filter_map(|c| c["ts"].as_f64()).chain(record.iter().filter_map(|r| r["at"].as_f64())).fold(f64::MAX, f64::min);
    let start = if start == f64::MAX { 0.0 } else { start };
    let mut result = results(record, start);
    let spans = spans(&calls);
    assign(&mut result, &spans);
    mark_waits(p, &mut result);
    models(p, &mut result);
    add_files(p, &mut result);
    add_reads(p, &mut result);
    add_prompts(run, &mut result);
    add_tools(&mut result, &log.map(|l| tool_calls(l, start, p.file_name().and_then(|n| n.to_str()).unwrap_or_default())).unwrap_or_default());
    for s in &mut result {
        s["parts"] = json!(parts(s["segments"].as_array().map(Vec::as_slice).unwrap_or_default()));
    }
    let force = record.iter().filter(|r| r["kind"] == "repair").count();
    json!({"project": p.file_name().and_then(|n| n.to_str()).unwrap_or_default(),
           "folder": p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).display().to_string(), "start": start,
           "end": result.last().map_or(start, |s| num(s, "end")), "steps": result,
           "tokens": spans.iter().map(|s| num(s, "tokens")).sum::<f64>() as u64,
           "cost": (spans.iter().map(|s| num(s, "cost")).sum::<f64>() * 100.0).round() / 100.0,
           "repair": force, "map": run.map(), "pending": pending(&spans, &result)})
}

/// One entry per atom result, in order, each with its start (the result before it), end, the hooks that ran
/// around it and its rounds with their reasons. An atom that runs again after the repair sent the run back is
/// "(again)".
fn results(record: &[Value], start: f64) -> Vec<Value> {
    let (mut out, mut hooks, mut rounds, mut last, mut round_at): (Vec<Value>, Vec<Value>, Vec<String>, f64, Option<f64>) =
        (vec![], vec![], vec![], start, None);
    let mut ran: Vec<String> = vec![];
    for r in record {
        let kind = text(r, "kind");
        if kind == "repair" {
            ran = out.iter().map(|s| text(s, "name")).chain([text(r, "step")]).collect();
        }
        if kind == "round" {
            rounds.push(text(r, "rationale").chars().take(600).collect());
            round_at.get_or_insert(num(r, "at"));
        }
        if kind == "hook" {
            hooks.push(hook(r));
        }
        if NOT_RESULTS.contains(&kind.as_str()) {
            continue;
        }
        let name = text(r, "step");
        let again = kind != "repair" && ran.contains(&name);
        let why = text(r, "rationale");
        // a refreshed atom did no work, and a stale line only says why the atom runs again
        let idle = matches!(kind.as_str(), "skipped" | "refreshed" | "stale") || (kind == "tool" && IDLE.iter().any(|i| why.to_lowercase().contains(i)));
        out.push(json!({"name": format!("{name}{}", if again { " (again)" } else { "" }), "id": r["id"], "phase": phase(&name),
                        "kind": kind, "met": r["met"], "start": last, "end": num(r, "at"), "commit": r["commit"],
                        "rounds": rounds.len(), "why_rounds": rounds, "round_at": round_at, "hooks": hooks,
                        "rationale": why.chars().take(400).collect::<String>(), "segments": [], "inactive": idle,
                        "agent": kind == "done" && !why.starts_with("without a session")}));
        (hooks, rounds, last, round_at) = (vec![], vec![], num(r, "at"), None);
    }
    out
}

/// The phase number of an atom's label ("6" of "6.3-U1 transform").
fn phase(step: &str) -> String {
    let first = step.split(' ').next().unwrap_or_default().split('.').next().unwrap_or_default();
    if first.chars().all(|c| c.is_ascii_digit()) && !first.is_empty() { first.into() } else { "end".into() }
}

/// A hook's record line ("before declared inputs: …") as when it ran, its name, its evaluation and why.
fn hook(entry: &Value) -> Value {
    let why = text(entry, "rationale");
    let (head, rest) = why.split_once(": ").unwrap_or((&why, ""));
    let words: Vec<&str> = head.split(' ').collect();
    let cut = if words.first() == Some(&"phase") { 3 } else { 1 }.min(words.len());
    let name = words[cut..].join(" ");
    json!({"when": words[..cut].join(" "), "name": name.trim_start_matches("hook-").replace('-', " "), "met": entry["met"],
           "why": rest.chars().take(300).collect::<String>()})
}

fn outcome(call: &Value) -> &Value {
    &call["outcome"]
}

/// A call's category and label: the worker's first session, a round session, the repair, the critic, a check, a
/// hook, a human answer.
fn category(call: &Value, sessions: &mut std::collections::HashMap<String, u32>) -> (&'static str, String) {
    match call["kind"].as_str().unwrap_or_default() {
        "run" => {
            let name = text(outcome(call), "atom");
            if name == "repair" {
                return ("repair", "repair session".into());
            }
            let n = sessions.entry(name.clone()).or_default();
            *n += 1;
            if *n == 1 { ("agent", format!("session {name}")) } else { ("round", format!("round session {name}")) }
        }
        "evaluate" => {
            let name = text(call, "evaluator");
            match name.strip_prefix("hook-") {
                Some(hook) => ("hooks", hook.into()),
                None if num(call, "tokens") > 0.0 || call["critic"].as_bool().unwrap_or(false) => ("critic", name),
                None => ("check", name),
            }
        }
        "gate" => ("human", text(call, "msg").chars().take(80).collect()),
        other => ("driver", other.into()),
    }
}

/// Each call as a span from the call before it to its own end; a session's span is its own seconds, the rest
/// before it is the driver's (worktrees, commits, prompts).
fn spans(calls: &[Value]) -> Vec<Value> {
    let (mut out, mut last, mut sessions) = (vec![], None::<f64>, std::collections::HashMap::new());
    let (mut tokens, mut cost) = (0.0, 0.0);
    for c in calls.iter().filter(|c| c["ts"].is_number()) {
        let ts = num(c, "ts");
        if c["kind"] == "note" {
            last = Some(ts);
            continue;
        }
        let (cat, label) = category(c, &mut sessions);
        let mut begin = last.unwrap_or(ts);
        let mut used = (num(c, "tokens"), num(c, "cost"));
        if c["kind"] == "run" {
            let secs = num(outcome(c), "secs");
            if ts - secs > begin {
                out.push(json!({"cat": "driver", "label": "driver", "start": begin, "end": ts - secs}));
            }
            begin = begin.max(ts - secs);
            // rlt reports the run's running totals: a session's share is the growth since the one before
            let own = |now: f64, running: &mut f64| { let d = if now >= *running { now - *running } else { now }; *running = now; d };
            used = (own(num(outcome(c), "tokens"), &mut tokens), own(num(outcome(c), "cost"), &mut cost));
        }
        let evaluation = &c["evaluation"];
        out.push(json!({"cat": cat, "label": label, "start": begin, "end": ts, "tokens": used.0, "cost": used.1,
                        "session": outcome(c)["session"], "met": evaluation["met"],
                        "why": text(evaluation, "rationale").chars().take(300).collect::<String>()}));
        last = Some(ts);
    }
    out
}

/// Puts each call span into the atom whose time it ends in, clipped to it; time no call covers is the driver's.
fn assign(result: &mut [Value], spans: &[Value]) {
    for span in spans {
        let Some(step) = result.iter_mut().find(|s| num(s, "end") >= num(span, "end")) else { continue };
        let (lo, hi) = (num(span, "start").max(num(step, "start")), num(span, "end").min(num(step, "end")));
        if hi > lo {
            let mut clipped = span.clone();
            clipped["start"] = json!(lo);
            clipped["end"] = json!(hi);
            if let Some(s) = step["segments"].as_array_mut() {
                s.push(clipped);
            }
        }
    }
    for step in result.iter_mut() {
        let covered: f64 = step["segments"].as_array().into_iter().flatten().map(|s| num(s, "end") - num(s, "start")).sum();
        let rest = num(step, "end") - num(step, "start") - covered;
        if rest > 1.0 {
            let end = num(step, "end");
            if let Some(s) = step["segments"].as_array_mut() {
                s.push(json!({"cat": "driver", "label": "not in rlt's call log", "start": end - rest, "end": end}));
            }
        }
    }
}

/// The run's waits for a human answer (an ask opened to answered, or to now while open).
fn waits(project: &Path) -> Vec<(f64, f64, String)> {
    let mut open: Vec<Value> = vec![];
    let mut out = vec![];
    for a in lines(&project.join("rlt/private/asks.jsonl")) {
        match a["state"].as_str() {
            Some("open") => open.push(a),
            Some("answered") => {
                if let Some(i) = open.iter().position(|o| o["id"] == a["id"]) {
                    let ask = open.remove(i);
                    out.push((num(&ask, "ts"), num(&a, "ts"), text(&ask, "question")));
                }
            }
            _ => {}
        }
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    out.extend(open.iter().map(|a| (num(a, "ts"), now, text(a, "question"))));
    out
}

/// Marks each atom's waits for a human answer (a resumed run's earlier part has no call log, so its waits show only
/// in rlt's asks): the part of an atom's driver time inside a wait becomes a `human` segment.
fn mark_waits(project: &Path, result: &mut [Value]) {
    for (from, to, question) in waits(project) {
        for step in result.iter_mut() {
            let (lo, hi) = (from.max(num(step, "start")), to.min(num(step, "end")));
            let segs: Vec<Value> = step["segments"].as_array().cloned().unwrap_or_default();
            if hi - lo <= 1.0 || segs.iter().any(|s| s["cat"] == "human" && num(s, "start") < hi && num(s, "end") > lo) {
                continue;
            }
            let mut kept: Vec<Value> = segs.iter().flat_map(|s| outside(s, lo, hi)).collect();
            kept.push(json!({"cat": "human", "label": question.chars().take(80).collect::<String>(), "start": lo, "end": hi}));
            kept.sort_by(|a, b| num(a, "start").total_cmp(&num(b, "start")));
            step["segments"] = json!(kept);
        }
    }
}

/// The segment with one number changed.
fn with(seg: &Value, key: &str, value: f64) -> Value {
    let mut copy = seg.clone();
    copy[key] = json!(value);
    copy
}

/// A driver segment without the time from lo to hi; any other segment as it is.
fn outside(seg: &Value, lo: f64, hi: f64) -> Vec<Value> {
    if seg["cat"] != "driver" || num(seg, "end") <= lo || num(seg, "start") >= hi {
        return vec![seg.clone()];
    }
    let mut out = vec![];
    if num(seg, "start") < lo {
        out.push(with(seg, "end", lo));
    }
    if num(seg, "end") > hi {
        out.push(with(seg, "start", hi));
    }
    out
}

/// Per rlt session, the agents and models it ran with (rlt's report: worker, and "ruler" the critic).
fn used(project: &Path) -> std::collections::HashMap<u64, Vec<Value>> {
    let report: Value = std::fs::read_to_string(project.join("rlt/private/report.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    report["session_log"].as_array().into_iter().flatten().filter_map(|s| Some((s["session"].as_u64()?, s["usage"].as_array().into_iter().flatten()
        .map(|u| json!({"role": if u["role"] == "ruler" { json!("critic") } else { u["role"].clone() }, "agent": u["agent"], "model": u["model"]})).collect())))
        .collect()
}

/// Adds to each atom the agents and models its sessions used.
fn models(project: &Path, result: &mut [Value]) {
    let sessions = used(project);
    for s in result.iter_mut() {
        let mut ran: Vec<Value> = vec![];
        for g in s["segments"].as_array().into_iter().flatten() {
            for u in g["session"].as_u64().and_then(|n| sessions.get(&n)).into_iter().flatten() {
                if !ran.contains(u) {
                    ran.push(u.clone());
                }
            }
        }
        if !ran.is_empty() {
            s["used"] = json!(ran);
        }
    }
}

/// Gives each atom the files its commit changed since the result before it (the first since its own before-ref). The
/// `git diff` calls are independent and each takes a workflow start, so they run side by side.
fn add_files(project: &Path, result: &mut [Value]) {
    let mut before: Option<String> = None;
    let mut jobs: Vec<(String, String)> = vec![];
    for s in result.iter() {
        let key = s["id"].as_str().unwrap_or_default().to_string();
        let since = before.clone().unwrap_or_else(|| format!("refs/rlt/before/{key}"));
        let commit = s["commit"].as_str().filter(|c| !c.is_empty()).map(String::from);
        jobs.push((since, commit.clone().unwrap_or_default()));
        if commit.is_some() {
            before = commit;
        }
    }
    let changed = diffs(project, &jobs);
    for (s, outputs) in result.iter_mut().zip(changed) {
        s["files"] = json!({"outputs": {"files": outputs.iter().take(SHOWN).collect::<Vec<_>>(), "more": outputs.len().saturating_sub(SHOWN)}});
    }
}

/// Gives each atom the files its agents read, from the recorded activity (`rlt/private/activity.jsonl`): the first read
/// of a file counts, in the order of the reads. An atom run again shows what its agents read in all its runs.
fn add_reads(project: &Path, result: &mut [Value]) {
    let mut by: std::collections::HashMap<String, Vec<String>> = Default::default();
    for e in lines(&crate::paths::activity_jsonl(project)).iter().filter(|e| e["kind"] == "read") {
        let step = e["step"].as_str().unwrap_or_default().to_string();
        let seen = by.entry(step).or_default();
        for path in e["paths"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !seen.iter().any(|p| p == path) {
                seen.push(path.to_string());
            }
        }
    }
    for s in result.iter_mut() {
        let name = s["name"].as_str().unwrap_or_default().trim_end_matches(" (again)").to_string();
        let read = by.get(&name).map(Vec::as_slice).unwrap_or_default();
        if !read.is_empty() {
            s["files"]["inputs"] = json!({"files": read.iter().take(SHOWN).collect::<Vec<_>>(), "more": read.len().saturating_sub(SHOWN)});
        }
    }
}

/// Gives each agent atom the files that make up what its worker and critic get: its prompt and its review rubric (absolute
/// paths, where they exist), and `brief: true` when the assembled brief can be shown (`/api/process?report=brief`).
fn add_prompts(run: &Run, result: &mut [Value]) {
    use super::format::{Kind, Review};
    for s in result.iter_mut() {
        let key = s["id"].as_str().unwrap_or_default().to_string();
        let Some(num) = run.list.iter().filter(|n| key == n.id || key.starts_with(&format!("{}-", n.id))).max_by_key(|n| n.id.len()) else { continue };
        let Some(step) = run.spec.phases.iter().find_map(|p| super::brief::find(&p.nodes, &num.id)) else { continue };
        let dirs = &run.spec.dirs;
        let prompt = step.prompt.clone().unwrap_or_else(|| format!("{}/{}.md", dirs.prompts, step.id));
        let rubric = match &step.review {
            Some(Review::File(f)) => Some(f.clone()),
            Some(Review::On(true)) => Some(format!("{}/{}-review.md", dirs.reviews, step.id)),
            _ => None,
        };
        let there = |rel: &str| Some(run.home.join(rel)).filter(|f| f.is_file()).map(|f| f.display().to_string());
        if step.kind == Kind::Agent {
            s["prompts"] = json!({"prompt": there(&prompt), "rubric": rubric.as_deref().and_then(there), "brief": true});
        }
    }
}

/// The files each `(since, commit)` pair changed, in the order of the pairs; none for a pair without a commit.
fn diffs(project: &Path, jobs: &[(String, String)]) -> Vec<Vec<String>> {
    const SIDE_BY_SIDE: usize = 32;
    let one = |(since, commit): &(String, String)| -> Vec<String> {
        if commit.is_empty() {
            return vec![];
        }
        std::process::Command::new("git").args(["-C", &project.display().to_string(), "diff", "--name-only", since, commit])
            .output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).lines().map(String::from).collect()).unwrap_or_default()
    };
    let mut out = Vec::with_capacity(jobs.len());
    for chunk in jobs.chunks(SIDE_BY_SIDE) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunk.iter().map(|job| scope.spawn(move || one(job))).collect();
            out.extend(handles.into_iter().map(|h| h.join().unwrap_or_default()));
        });
    }
    out
}

/// The tool a call ran: the agent's own (read, write, edit, …), or a shell command's program ("mvn" of "$ cd app && mvn
/// -q test"); "shell" where the log shows only the command's description.
fn tool_of(text: &str) -> String {
    let Some(command) = text.strip_prefix("$ ") else { return text.split(' ').next().unwrap_or_default().to_string() };
    let program = command.split(['&', ';', '|']).map(str::trim).filter(|p| !p.is_empty())
        .filter(|p| !["cd", "mkdir", "export", "set"].contains(&p.split(' ').next().unwrap_or_default()))
        .find_map(|p| p.split(' ').find(|w| !w.contains('=')).map(String::from)).unwrap_or_default();
    let name = program.rsplit('/').next().unwrap_or_default();
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c)) { name.into() } else { "shell".into() }
}

/// The pattern that cuts the project folder `name`'s path off a path in a call.
fn folder_cut(name: &str) -> Option<regex::Regex> {
    regex::Regex::new(&format!(r"(?:/[^\s/]+)*/{}/", regex::escape(name))).ok()
}

/// A call as shown: a shell command as logged, another tool's argument alone; paths into the project folder relative.
fn call_label(text: &str, cut: Option<&regex::Regex>) -> String {
    let shown = if text.starts_with("$ ") { text } else { text.split_once(' ').map_or("", |(_, rest)| rest) };
    let cut = cut.map_or_else(|| shown.to_string(), |re| re.replace_all(shown, "").to_string());
    cut.chars().take(200).collect()
}

/// The agent sessions' tool calls in the driver's log (`HH:MM:SS | 🔧 <call>`, its result `HH:MM:SS |    ↳ …`), each from
/// its call to its result; calls in one turn get their results in order, a call a session ended without one takes no time.
fn tool_calls(log: &Path, start: f64, name: &str) -> Vec<Value> {
    let (call, result, session) = (regex::Regex::new(r"^(\d\d:\d\d:\d\d) \| 🔧 (.*)$"), regex::Regex::new(r"^(\d\d:\d\d:\d\d) \|    ↳ "),
                                   regex::Regex::new(r"^\d\d:\d\d:\d\d \| (?:▶ session init|✅ RESULT)"));
    let (Ok(call), Ok(result), Ok(session)) = (call, result, session) else { return vec![] };
    // the log's times are the driver's wall clock on the run's day; one well before the run's start is past midnight
    let zone = jiff::tz::TimeZone::system();
    let day = jiff::Timestamp::from_second(start as i64).map(|ts| ts.to_zoned(zone.clone()).date()).unwrap_or_default();
    let at = |hms: &str| -> f64 {
        let mut p = hms.split(':').filter_map(|p| p.parse::<i8>().ok());
        let (h, m, s) = (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0));
        let secs = day.at(h, m, s, 0).to_zoned(zone.clone()).map_or(start, |z| z.timestamp().as_second() as f64);
        if secs < start - 3600.0 { secs + 86400.0 } else { secs }
    };
    let cut = folder_cut(name);
    let (mut out, mut waiting): (Vec<Value>, Vec<usize>) = (vec![], vec![]);
    for line in std::fs::read_to_string(log).unwrap_or_default().lines() {
        if let Some(c) = call.captures(line) {
            out.push(json!({"tool": tool_of(&c[2]), "label": call_label(&c[2], cut.as_ref()), "start": at(&c[1]), "end": null}));
            waiting.push(out.len() - 1);
        } else if let (Some(r), false) = (result.captures(line), waiting.is_empty()) {
            let i = waiting.remove(0);
            out[i]["end"] = json!(at(&r[1]));
        } else if session.is_match(line) {
            waiting.clear();
        }
    }
    for c in &mut out {
        if c["end"].is_null() {
            c["end"] = c["start"].clone();
        }
    }
    out
}

/// Puts each tool call into the atom whose time it starts in.
fn add_tools(result: &mut [Value], calls: &[Value]) {
    for s in result.iter_mut() {
        s["tools"] = json!([]);
    }
    for c in calls {
        if let Some(step) = result.iter_mut().find(|s| num(s, "end") >= num(c, "start")) {
            if num(c, "start") >= num(step, "start") {
                if let Some(list) = step["tools"].as_array_mut() {
                    list.push(c.clone());
                }
            }
        }
    }
}

/// The segments as substeps, in time order, without the driver's; consecutive hooks as one.
fn parts(segments: &[Value]) -> Vec<Value> {
    let mut sorted: Vec<&Value> = segments.iter().collect();
    sorted.sort_by(|a, b| num(a, "start").total_cmp(&num(b, "start")));
    let mut out: Vec<Value> = vec![];
    for seg in sorted {
        let cat = seg["cat"].as_str().unwrap_or_default();
        let Some((_, role)) = ROLE.iter().find(|(c, _)| *c == cat) else { continue };
        if *role == "hooks" && out.last().is_some_and(|l| l["role"] == "hooks") {
            fold(out.last_mut().expect("checked"), seg);
        } else {
            let named = ["check", "critique", "hooks", "human"].contains(role);
            out.push(json!({"role": role, "label": if named { text(seg, "label") } else { String::new() }, "start": seg["start"], "end": seg["end"],
                            "secs": ((num(seg, "end") - num(seg, "start")) * 10.0).round() / 10.0, "met": seg["met"], "why": text(seg, "why"),
                            "cost": (num(seg, "cost") * 10000.0).round() / 10000.0, "count": 1}));
        }
    }
    out
}

/// Adds one hook to the folded hooks line: its name and time; a failing hook's evaluation and reason win.
fn fold(hooks: &mut Value, seg: &Value) {
    hooks["end"] = seg["end"].clone();
    hooks["secs"] = json!(((num(hooks, "secs") + num(seg, "end") - num(seg, "start")) * 10.0).round() / 10.0);
    hooks["count"] = json!(hooks["count"].as_u64().unwrap_or(1) + 1);
    hooks["label"] = json!(format!("{}, {}", text(hooks, "label"), text(seg, "label")));
    if seg["met"] == false {
        hooks["met"] = json!(false);
        hooks["why"] = json!(format!("{}: {}", text(seg, "label"), text(seg, "why")));
    }
}

/// The substeps after the last result: the running atom's, which has no result yet.
fn pending(spans: &[Value], result: &[Value]) -> Vec<Value> {
    let last = result.last().map_or(f64::MIN, |s| num(s, "end"));
    parts(&spans.iter().filter(|s| num(s, "end") > last).cloned().collect::<Vec<_>>())
}

/// The text form of the profile: per atom its minutes by role, the totals last.
pub fn render(report: &Value) -> String {
    let mut out: Vec<String> = report["steps"].as_array().into_iter().flatten().map(|s| {
        let mut by: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
        for g in s["segments"].as_array().into_iter().flatten() {
            *by.entry(text(g, "cat")).or_default() += num(g, "end") - num(g, "start");
        }
        let split: Vec<String> = by.iter().map(|(k, v)| format!("{k} {:.1}", v / 60.0)).collect();
        format!("{:6.1} min  {}  [{}]", (num(s, "end") - num(s, "start")) / 60.0, text(s, "name"), split.join(", "))
    }).collect();
    out.push(format!("tokens {}, cost ${:.2}, repair {}", report["tokens"], num(report, "cost"), report["repair"]));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(kind: &str, ts: u64, extra: Value) -> Value {
        let mut c = json!({"kind": kind, "ts": ts});
        c.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        c
    }

    /// A session's span is its own seconds; the time before it is the driver's; hooks fold into one substep.
    #[test]
    fn a_sessions_span_is_its_own_seconds_and_the_rest_is_the_drivers() {
        let calls = vec![call("note", 100, json!({})),
                         call("run", 200, json!({"outcome": {"atom": "a", "secs": 60, "tokens": 10, "cost": 0.5, "session": 1}})),
                         call("evaluate", 210, json!({"evaluator": "hook-x", "evaluation": {"met": true}, "tokens": 0, "cost": 0.0})),
                         call("evaluate", 220, json!({"evaluator": "hook-y", "evaluation": {"met": false, "rationale": "bad"}, "tokens": 0, "cost": 0.0})),
                         call("run", 400, json!({"outcome": {"atom": "a", "secs": 100, "tokens": 15, "cost": 0.7, "session": 2}}))];
        let s = spans(&calls);
        let cats: Vec<&str> = s.iter().map(|x| x["cat"].as_str().unwrap()).collect();
        assert_eq!(cats, ["driver", "agent", "hooks", "hooks", "driver", "round"]);
        assert_eq!(s[1]["start"], 140.0);
        assert_eq!(s[5]["tokens"], 5.0, "the growth of the running totals");
        let p = parts(&s);
        assert_eq!(p.iter().map(|x| x["role"].as_str().unwrap()).collect::<Vec<_>>(), ["do", "hooks", "round"]);
        assert_eq!(p[1]["count"], 2);
        assert_eq!(p[1]["met"], false);
        assert_eq!(p[1]["why"], "hook-y: bad".replace("hook-", ""));
    }

    /// A span goes into the atom whose time it ends in, clipped; what no call covers is the driver's.
    #[test]
    fn spans_go_into_the_atom_they_end_in_and_the_uncovered_time_is_the_drivers() {
        let mut result = results(&[json!({"step": "a", "kind": "done", "met": true, "rationale": "", "at": 100})], 0.0);
        assign(&mut result, &[json!({"cat": "agent", "label": "s", "start": 20.0, "end": 60.0})]);
        let cats: Vec<String> = result[0]["segments"].as_array().unwrap().iter().map(|s| text(s, "cat")).collect();
        assert_eq!(cats, ["agent", "driver"]);
        assert_eq!(result[0]["segments"][1]["label"], "not in rlt's call log");
    }

    /// A wait for a human takes its time out of the atom's driver time.
    #[test]
    fn a_wait_for_a_human_is_carved_out_of_the_drivers_time() {
        let driver = json!({"cat": "driver", "label": "d", "start": 0.0, "end": 100.0});
        let parts = outside(&driver, 30.0, 60.0);
        assert_eq!((num(&parts[0], "end"), num(&parts[1], "start")), (30.0, 60.0));
        assert_eq!(outside(&json!({"cat": "agent", "start": 0.0, "end": 100.0}), 30.0, 60.0).len(), 1);
    }

    /// A hook's line gives when, name, evaluation and why.
    #[test]
    fn a_hook_line_gives_when_name_and_why() {
        let h = hook(&json!({"rationale": "before hook-declared-inputs: every input exists", "met": true}));
        assert_eq!((h["when"].as_str(), h["name"].as_str(), h["why"].as_str()), (Some("before"), Some("declared inputs"), Some("every input exists")));
        let h = hook(&json!({"rationale": "phase ingest after x: why", "met": false}));
        assert_eq!(h["when"], "phase ingest after");
    }

    /// A tool call's program and label, and the calls of a driver log with their results.
    #[test]
    fn tool_calls_come_from_the_drivers_log() {
        assert_eq!(tool_of("$ cd app && mvn -q test"), "mvn");
        assert_eq!(tool_of("$ Run the tests"), "shell");
        assert_eq!(tool_of("read src/a.rs"), "read");
        assert_eq!(call_label("read /x/proj/src/a.rs", folder_cut("proj").as_ref()), "src/a.rs");
        let log = std::env::temp_dir().join(format!("rlt-toolcalls-{}.log", std::process::id()));
        std::fs::write(&log, "12:00:01 | 🔧 read a.rs\n12:00:03 |    ↳ 10 lines\n12:00:05 | 🔧 $ mvn test\n12:00:09 | ✅ RESULT\n").unwrap();
        let start = jiff::civil::date(2026, 1, 1).at(12, 0, 0, 0).to_zoned(jiff::tz::TimeZone::system()).unwrap().timestamp().as_second() as f64;
        let calls = tool_calls(&log, start, "proj");
        let _ = std::fs::remove_file(&log);
        assert_eq!(calls.len(), 2);
        assert_eq!(num(&calls[0], "end") - num(&calls[0], "start"), 2.0);
        assert_eq!(calls[1]["end"], calls[1]["start"], "a call a session ended without a result takes no time");
    }

    /// What an atom's agents read comes from the recorded activity, an atom run again included.
    #[test]
    fn the_files_an_atom_read_come_from_the_activity() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(crate::paths::private_dir(d.path())).unwrap();
        std::fs::write(crate::paths::activity_jsonl(d.path()),
            "{\"step\":\"1.1 a\",\"kind\":\"read\",\"paths\":[\"x.vb\"]}\n{\"step\":\"1.1 a\",\"kind\":\"read\",\"paths\":[\"x.vb\",\"y.vb\"]}\n{\"step\":\"1.1 a\",\"kind\":\"write\",\"paths\":[\"z.vb\"]}\n").unwrap();
        let mut r = vec![json!({"name": "1.1 a", "files": {}}), json!({"name": "1.1 a (again)", "files": {}}), json!({"name": "1.2 b", "files": {}})];
        add_reads(d.path(), &mut r);
        assert_eq!(r[0]["files"]["inputs"]["files"], json!(["x.vb", "y.vb"]));
        assert_eq!(r[1]["files"]["inputs"]["files"], json!(["x.vb", "y.vb"]));
        assert!(r[2]["files"]["inputs"].is_null());
    }

    /// An agent atom gets its prompt, its rubric (where the files are) and the brief; a script atom gets nothing.
    #[test]
    fn an_agent_atom_names_its_prompt_and_rubric() {
        let d = tempfile::tempdir().unwrap();
        let (home, project) = (d.path().join("home/process"), d.path().join("project"));
        for dir in ["prompts", "evaluators"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(home.join("prompts/work.md"), "do it").unwrap();
        std::fs::write(home.join("evaluators/work-review.md"), "rate it").unwrap();
        std::fs::write(home.with_extension("yaml"), "workflow: { seq: [{ id: a, name: A, seq: [{ task: { id: work, name: Work, review: true } }, { script: { id: tool, name: Tool, run: x.sh } }, { task: { id: bare, name: Bare } }] }] }\n").unwrap();
        let run = Run::open(&home.with_extension("yaml"), &project).unwrap();
        let mut r = vec![json!({"id": "work"}), json!({"id": "tool"}), json!({"id": "bare"})];
        add_prompts(&run, &mut r);
        let at = |f: &str| run.home.join(f).display().to_string();
        assert_eq!(r[0]["prompts"], json!({"prompt": at("prompts/work.md"), "rubric": at("evaluators/work-review.md"), "brief": true}));
        assert!(r[1]["prompts"].is_null());
        assert_eq!(r[2]["prompts"], json!({"prompt": null, "rubric": null, "brief": true}));
    }

    /// An atom run again after the repair sent the run back is marked, and an idle tool atom is inactive.
    #[test]
    fn an_atom_again_after_the_repair_is_marked_and_an_idle_one_inactive() {
        let record = vec![json!({"step": "1.1 a", "kind": "done", "met": true, "rationale": "x", "at": 10}),
                          json!({"step": "1.2 b", "kind": "repair", "met": true, "rationale": "re-enter at a: x", "at": 20}),
                          json!({"step": "1.1 a", "kind": "done", "met": true, "rationale": "x", "at": 30}),
                          json!({"step": "1.3 c", "kind": "tool", "met": true, "rationale": "it doesn't apply", "at": 40})];
        let r = results(&record, 0.0);
        assert_eq!(r[2]["name"], "1.1 a (again)");
        assert_eq!(r[3]["inactive"], true);
        assert_eq!(phase("6.3-U1 x"), "6");
        assert_eq!(phase("end"), "end");
    }
}
