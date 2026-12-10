//! Claude's `stream-json` → what the agent did: the wire-format half of the activity record.
//!
//! One stream line becomes zero or more [`RawActivity`] in Claude's own terms (the path as the tool was given it, the
//! command as written). [`crate::activity`] makes them project-relative and stores them; it knows no wire format, as
//! this module knows no project folder.

use serde_json::Value;

/// The longest snippet (new text of an edit or a write) kept, in bytes.
const SNIPPET_MAX: usize = 4096;
/// The longest label, message or command text kept, in characters.
const TEXT_MAX: usize = 300;

/// One thing an agent did, as one stream line reports it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawActivity {
    /// the agent's session id, when the line carries one
    pub session: Option<String>,
    /// `read`, `edit`, `write`, `run`, `search`, `tool` (any other), `think` (its own words) or `result`
    pub kind: &'static str,
    /// the file or folder a tool names, as given (absolute or relative); empty for none
    pub path: String,
    /// the lines a read covers, first and last (1-based), when it names a range
    pub lines: Option<(u64, u64)>,
    /// the shell command of a `run`
    pub command: String,
    /// a readable one-liner: "Reads frmStart.vb (120–260)"
    pub label: String,
    /// a message's text, a search pattern, a result's text
    pub text: String,
    /// the new text of an edit or a write, cut at [`SNIPPET_MAX`]
    pub snippet: String,
    /// the output tokens the line's message used, on its first item only (so a sum never counts them twice)
    pub tokens: Option<u64>,
}

/// Everything a stream line says the agent did.
pub fn parse(line: &str) -> Vec<RawActivity> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
    let session = v.get("session_id").and_then(Value::as_str).map(str::to_string);
    let mut out = match v.get("type").and_then(Value::as_str) {
        Some("assistant") => assistant_items(&v),
        Some("result") => vec![result_item(&v)],
        _ => vec![],
    };
    if let Some(first) = out.first_mut() {
        first.tokens = v.pointer("/message/usage/output_tokens").and_then(Value::as_u64);
    }
    for item in &mut out {
        item.session = session.clone();
    }
    out
}

/// The items of an `assistant` line: its messages and its tool calls, in order.
fn assistant_items(v: &Value) -> Vec<RawActivity> {
    let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else { return vec![] };
    blocks
        .iter()
        .filter_map(|b| match b.get("type").and_then(Value::as_str) {
            Some("text") => text_item(b),
            Some("tool_use") => Some(tool_item(b)),
            _ => None,
        })
        .collect()
}

/// The agent's own words between tool calls. Never its thinking blocks.
fn text_item(b: &Value) -> Option<RawActivity> {
    let text = squash(b.get("text").and_then(Value::as_str)?);
    if text.is_empty() {
        return None;
    }
    Some(RawActivity { kind: "think", label: cut(&text, TEXT_MAX), text: cut(&text, TEXT_MAX), ..Default::default() })
}

/// The terminal event of a session.
fn result_item(v: &Value) -> RawActivity {
    let text = cut(&squash(v.get("result").and_then(Value::as_str).unwrap_or("")), TEXT_MAX);
    RawActivity { kind: "result", label: "Finishes the session".into(), text, ..Default::default() }
}

/// One tool call, by tool.
fn tool_item(b: &Value) -> RawActivity {
    let name = b.get("name").and_then(Value::as_str).unwrap_or("?");
    let input = b.get("input").cloned().unwrap_or(Value::Null);
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match name {
        "Read" => {
            let path = s("file_path");
            let lines = read_range(&input);
            RawActivity { kind: "read", label: format!("Reads {}{}", base(&path), range_label(lines)), path, lines, ..Default::default() }
        }
        "Edit" | "MultiEdit" | "NotebookEdit" => {
            let path = if name == "NotebookEdit" { s("notebook_path") } else { s("file_path") };
            RawActivity { kind: "edit", label: format!("Edits {}", base(&path)), path, snippet: edit_text(&input), ..Default::default() }
        }
        "Write" => {
            let path = s("file_path");
            RawActivity { kind: "write", label: format!("Writes {}", base(&path)), path, snippet: cut_bytes(&s("content"), SNIPPET_MAX), ..Default::default() }
        }
        "Bash" => {
            let command = s("command");
            let said = s("description");
            let label = if said.is_empty() { format!("Runs {}", cut(&squash(&command), 120)) } else { cut(&squash(&said), 160) };
            RawActivity { kind: "run", label, command: cut(&command, TEXT_MAX * 2), ..Default::default() }
        }
        "Grep" | "Glob" => {
            let pattern = s("pattern");
            RawActivity { kind: "search", label: format!("Searches for {}", cut(&pattern, 80)), path: s("path"), text: cut(&pattern, TEXT_MAX), ..Default::default() }
        }
        other => RawActivity { kind: "tool", label: format!("Uses {other}"), text: other.to_string(), ..Default::default() },
    }
}

/// The new text an edit puts in: one `new_string`, or every edit's of a `MultiEdit`.
fn edit_text(input: &Value) -> String {
    if let Some(n) = input.get("new_string").and_then(Value::as_str) {
        return cut_bytes(n, SNIPPET_MAX);
    }
    let all: Vec<&str> = input
        .get("edits")
        .and_then(Value::as_array)
        .map(|es| es.iter().filter_map(|e| e.get("new_string").and_then(Value::as_str)).collect())
        .unwrap_or_default();
    cut_bytes(&all.join("\n"), SNIPPET_MAX)
}

/// The lines a `Read` covers: `offset` (first line) and `limit` (how many), where both are given.
fn read_range(input: &Value) -> Option<(u64, u64)> {
    let offset = input.get("offset").and_then(Value::as_u64)?;
    let limit = input.get("limit").and_then(Value::as_u64)?;
    (limit > 0).then(|| (offset.max(1), offset.max(1) + limit - 1))
}

/// " (120–260)" or nothing.
fn range_label(lines: Option<(u64, u64)>) -> String {
    lines.map(|(a, b)| format!(" ({a}–{b})")).unwrap_or_default()
}

/// The file name of a path, for a label.
fn base(path: &str) -> &str {
    path.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(path)
}

/// Whitespace runs to single spaces: a one-line text.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` cut to `max` characters, with an ellipsis where it was cut.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

/// `s` cut to at most `max` bytes, on a character boundary.
fn cut_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(blocks: &str) -> String {
        format!(r#"{{"type":"assistant","session_id":"s-1","message":{{"usage":{{"output_tokens":42}},"content":[{blocks}]}}}}"#)
    }

    #[test]
    fn a_read_with_a_range_names_its_lines() {
        let a = parse(&line(r#"{"type":"tool_use","name":"Read","input":{"file_path":"/p/a/Form.vb","offset":120,"limit":141}}"#));
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].kind, a[0].path.as_str(), a[0].lines), ("read", "/p/a/Form.vb", Some((120, 260))));
        assert_eq!(a[0].label, "Reads Form.vb (120–260)");
        assert_eq!(a[0].session.as_deref(), Some("s-1"));
    }

    #[test]
    fn a_read_without_a_range_has_none() {
        let a = parse(&line(r#"{"type":"tool_use","name":"Read","input":{"file_path":"x.rs"}}"#));
        assert_eq!(a[0].lines, None);
        assert_eq!(a[0].label, "Reads x.rs");
    }

    #[test]
    fn an_edit_and_a_write_carry_the_new_text() {
        let e = parse(&line(r#"{"type":"tool_use","name":"Edit","input":{"file_path":"/p/a.ts","old_string":"x","new_string":"let y = 1;"}}"#));
        assert_eq!((e[0].kind, e[0].snippet.as_str()), ("edit", "let y = 1;"));
        let m = parse(&line(r#"{"type":"tool_use","name":"MultiEdit","input":{"file_path":"/p/a.ts","edits":[{"new_string":"one"},{"new_string":"two"}]}}"#));
        assert_eq!(m[0].snippet, "one\ntwo");
        let w = parse(&line(r#"{"type":"tool_use","name":"Write","input":{"file_path":"/p/b.ts","content":"hello"}}"#));
        assert_eq!((w[0].kind, w[0].snippet.as_str(), w[0].label.as_str()), ("write", "hello", "Writes b.ts"));
    }

    #[test]
    fn a_snippet_is_cut_on_a_character_boundary() {
        let big = "é".repeat(SNIPPET_MAX);
        let w = parse(&line(&format!(r#"{{"type":"tool_use","name":"Write","input":{{"file_path":"f","content":"{big}"}}}}"#)));
        assert!(w[0].snippet.len() <= SNIPPET_MAX && !w[0].snippet.is_empty());
    }

    #[test]
    fn a_bash_call_uses_its_description_or_the_command() {
        let d = parse(&line(r#"{"type":"tool_use","name":"Bash","input":{"command":"cargo test","description":"Run the tests"}}"#));
        assert_eq!((d[0].kind, d[0].label.as_str(), d[0].command.as_str()), ("run", "Run the tests", "cargo test"));
        let c = parse(&line(r#"{"type":"tool_use","name":"Bash","input":{"command":"ls   -la\n/p"}}"#));
        assert_eq!(c[0].label, "Runs ls -la /p");
    }

    #[test]
    fn search_and_other_tools_are_named() {
        let g = parse(&line(r#"{"type":"tool_use","name":"Grep","input":{"pattern":"TODO","path":"/p/src"}}"#));
        assert_eq!((g[0].kind, g[0].path.as_str()), ("search", "/p/src"));
        let o = parse(&line(r#"{"type":"tool_use","name":"mcp__x__y","input":{}}"#));
        assert_eq!((o[0].kind, o[0].label.as_str()), ("tool", "Uses mcp__x__y"));
    }

    #[test]
    fn words_and_calls_come_in_order_and_the_tokens_count_once() {
        let a = parse(&line(r#"{"type":"text","text":"  I will\ncheck the limit "},{"type":"tool_use","name":"Read","input":{"file_path":"a"}},{"type":"thinking","thinking":"secret"}"#));
        assert_eq!(a.iter().map(|x| x.kind).collect::<Vec<_>>(), ["think", "read"]);
        assert_eq!(a[0].text, "I will check the limit");
        assert_eq!((a[0].tokens, a[1].tokens), (Some(42), None));
    }

    #[test]
    fn the_result_closes_a_session_and_other_lines_say_nothing() {
        let r = parse(r#"{"type":"result","session_id":"s-2","result":"All done\n","duration_ms":5}"#);
        assert_eq!((r[0].kind, r[0].text.as_str(), r[0].session.as_deref()), ("result", "All done", Some("s-2")));
        assert!(parse(r#"{"type":"system","subtype":"init"}"#).is_empty());
        assert!(parse("not json").is_empty());
        assert!(parse(&line(r#"{"type":"text","text":"   "}"#)).is_empty());
    }

    #[test]
    fn long_texts_are_cut_with_an_ellipsis() {
        let a = parse(&line(&format!(r#"{{"type":"text","text":"{}"}}"#, "w ".repeat(400))));
        assert!(a[0].text.chars().count() <= TEXT_MAX && a[0].text.ends_with('…'));
    }
}
