use crate::scope::{find_project_dir, norm, Scope, Tool};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Session {
    pub tool: Tool,
    pub start: String,
    pub end: String,
    pub messages: Vec<String>,
    pub tools: BTreeMap<String, usize>,
    pub tool_calls: usize,
    pub interrupts: usize,
}

#[derive(serde::Serialize, Default)]
pub struct Stats {
    pub sessions: usize,
    pub messages: usize,
    pub tool_calls: usize,
    pub interrupts: usize,
    pub average_message_chars: usize,
    pub first_day: String,
    pub last_day: String,
    pub top_tools: Vec<(String, usize)>,
    pub by_tool: Vec<(String, usize)>,
}

const SKIP_PREFIX: [&str; 17] = [
    "<system-reminder>",
    "<command-",
    "<local-command",
    "<task-notification>",
    "<bash-",
    "[Image",
    "Caveat:",
    "<user-prompt-submit-hook>",
    "This session is being continued",
    "<environment_context>",
    "# AGENTS.md instructions",
    "<user_instructions>",
    "<permissions",
    "<image",
    "</image>",
    "<turn_aborted>",
    "<subagent_notification>",
];

fn new(tool: Tool) -> Session {
    Session { tool, start: String::new(), end: String::new(), messages: Vec::new(), tools: BTreeMap::new(), tool_calls: 0, interrupts: 0 }
}

fn stamp(s: &mut Session, ts: Option<&str>) {
    if let Some(t) = ts {
        if s.start.is_empty() {
            s.start = t.to_string();
        }
        s.end = t.to_string();
    }
}

fn add_text(s: &mut Session, t: &str) {
    let t = t.trim();
    if t.starts_with("[Request interrupted by user") {
        s.interrupts += 1;
    } else if !t.is_empty() && !SKIP_PREFIX.iter().any(|p| t.starts_with(p)) {
        s.messages.push(t.to_string());
    }
}

fn call(s: &mut Session, name: &str) {
    *s.tools.entry(name.to_string()).or_default() += 1;
    s.tool_calls += 1;
}

fn texts(content: &Value) -> Vec<String> {
    match content {
        Value::String(s) => vec![s.clone()],
        Value::Array(items) => items
            .iter()
            .filter(|i| matches!(i["type"].as_str(), Some("text") | Some("input_text") | None))
            .filter_map(|i| i["text"].as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

fn lines(path: &Path) -> impl Iterator<Item = Value> {
    let file = fs::File::open(path).ok();
    file.into_iter().flat_map(|f| BufReader::new(f).lines().map_while(Result::ok)).filter_map(|l| serde_json::from_str::<Value>(&l).ok())
}

fn by_time(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut v: Vec<(SystemTime, PathBuf)> = files.drain(..).filter_map(|p| fs::metadata(&p).and_then(|m| m.modified()).ok().map(|t| (t, p))).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, p)| p).collect()
}

fn jsonl_in(dir: &Path, deep: bool, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if deep {
                jsonl_in(&p, true, out);
            }
        } else if p.extension().map(|x| x == "jsonl").unwrap_or(false) {
            out.push(p);
        }
    }
}

fn claude(path: &Path) -> Option<Session> {
    let mut s = new(Tool::Claude);
    for j in lines(path) {
        if j["isSidechain"] == true {
            continue;
        }
        let kind = j["type"].as_str().unwrap_or("");
        if kind != "user" && kind != "assistant" {
            continue;
        }
        stamp(&mut s, j["timestamp"].as_str());
        let content = &j["message"]["content"];
        if kind == "assistant" {
            for name in content.as_array().into_iter().flatten().filter(|i| i["type"] == "tool_use").filter_map(|i| i["name"].as_str()) {
                call(&mut s, name);
            }
        } else if j["isMeta"] != true {
            for t in texts(content) {
                add_text(&mut s, &t);
            }
        }
    }
    (!s.start.is_empty()).then_some(s)
}

fn codex(path: &Path) -> Option<Session> {
    let mut s = new(Tool::Codex);
    for j in lines(path) {
        let p = &j["payload"];
        stamp(&mut s, j["timestamp"].as_str());
        match (j["type"].as_str(), p["type"].as_str()) {
            (Some("response_item"), Some("message")) if p["role"] == "user" => {
                for t in texts(&p["content"]) {
                    add_text(&mut s, &t);
                }
            }
            (Some("response_item"), Some(k)) if k.ends_with("call") => {
                let name = p["name"].as_str().unwrap_or(if k == "local_shell_call" { "shell" } else { k });
                call(&mut s, name);
            }
            (Some("event_msg"), Some("turn_aborted")) => s.interrupts += 1,
            _ => {}
        }
    }
    (!s.start.is_empty()).then_some(s)
}

fn codex_cwd(path: &Path) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    let mut first = String::new();
    BufReader::new(f).read_line(&mut first).ok()?;
    let j: Value = serde_json::from_str(&first).ok()?;
    j["payload"]["cwd"].as_str().map(|c| norm(Path::new(c)))
}

fn gemini(path: &Path) -> Option<Session> {
    let mut s = new(Tool::Gemini);
    for j in lines(path) {
        if let Some(t) = j["startTime"].as_str() {
            stamp(&mut s, Some(t));
        }
        let kind = j["type"].as_str().unwrap_or("");
        if kind.is_empty() {
            continue;
        }
        stamp(&mut s, j["timestamp"].as_str());
        if kind == "user" {
            for t in texts(&j["content"]) {
                add_text(&mut s, &t);
            }
        }
        for name in j["toolCalls"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()) {
            call(&mut s, name);
        }
    }
    (!s.start.is_empty()).then_some(s)
}

fn antigravity(path: &Path) -> Option<Session> {
    let mut s = new(Tool::Antigravity);
    for j in lines(path) {
        stamp(&mut s, j["created_at"].as_str());
        if j["type"] == "USER_INPUT" {
            for t in texts(&j["content"]) {
                add_text(&mut s, &t);
            }
        }
        for name in j["tool_calls"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()) {
            call(&mut s, name);
        }
    }
    (!s.start.is_empty()).then_some(s)
}

fn take(found: impl Iterator<Item = Session>, limit: usize) -> Vec<Session> {
    found.filter(|s| !s.messages.is_empty()).take(limit).collect()
}

pub fn recent(sc: &Scope, limit: usize) -> Vec<Session> {
    let root = norm(&sc.root);
    let mut all = Vec::new();
    for tool in &sc.tools {
        match tool {
            Tool::Claude => {
                let mut files = Vec::new();
                if let Some(d) = find_project_dir(&sc.claude, &sc.root) {
                    jsonl_in(&d, false, &mut files);
                }
                all.extend(take(by_time(files).iter().filter_map(|p| claude(p)), limit));
            }
            Tool::Codex => {
                let mut files = Vec::new();
                jsonl_in(&sc.codex.join("sessions"), true, &mut files);
                let picked = by_time(files).into_iter().take(5000).filter(|p| codex_cwd(p).as_deref() == Some(root.as_str()));
                all.extend(take(picked.filter_map(|p| codex(&p)), limit));
            }
            Tool::Gemini => {
                let mut files = Vec::new();
                for e in fs::read_dir(sc.gemini.join("tmp")).into_iter().flatten().flatten() {
                    let d = e.path();
                    let owner = crate::scope::read_text(&d.join(".project_root")).map(|t| norm(Path::new(t.trim())));
                    if owner.as_deref() == Ok(root.as_str()) {
                        jsonl_in(&d.join("chats"), false, &mut files);
                    }
                }
                all.extend(take(by_time(files).iter().filter_map(|p| gemini(p)), limit));
            }
            Tool::Antigravity => {
                let base = sc.gemini.join("antigravity-cli");
                let mut ids: Vec<String> = Vec::new();
                for j in lines(&base.join("history.jsonl")) {
                    let ws = j["workspace"].as_str().map(|w| norm(Path::new(w)));
                    if ws.as_deref() == Some(root.as_str()) {
                        if let Some(id) = j["conversationId"].as_str() {
                            ids.retain(|x| x != id);
                            ids.push(id.to_string());
                        }
                    }
                }
                let files: Vec<PathBuf> = ids.iter().rev().map(|id| base.join("brain").join(id).join(".system_generated").join("logs").join("transcript.jsonl")).filter(|p| p.is_file()).collect();
                all.extend(take(files.iter().filter_map(|p| antigravity(p)), limit));
            }
        }
    }
    all
}

fn day(ts: &str) -> String {
    ts.chars().take(10).collect()
}

pub fn stats(list: &[Session]) -> Stats {
    let mut tools: BTreeMap<String, usize> = BTreeMap::new();
    let mut per: BTreeMap<Tool, usize> = BTreeMap::new();
    let mut st = Stats { sessions: list.len(), ..Default::default() };
    let mut chars = 0;
    for s in list {
        st.messages += s.messages.len();
        st.tool_calls += s.tool_calls;
        st.interrupts += s.interrupts;
        chars += s.messages.iter().map(|m| m.chars().count()).sum::<usize>();
        *per.entry(s.tool).or_default() += 1;
        for (k, v) in &s.tools {
            *tools.entry(k.clone()).or_default() += v;
        }
    }
    st.average_message_chars = if st.messages > 0 { chars / st.messages } else { 0 };
    st.first_day = list.iter().map(|s| day(&s.start)).min().unwrap_or_default();
    st.last_day = list.iter().map(|s| day(&s.end)).max().unwrap_or_default();
    let mut top: Vec<(String, usize)> = tools.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    top.truncate(8);
    st.top_tools = top;
    st.by_tool = per.into_iter().map(|(t, n)| (t.label().to_string(), n)).collect();
    st
}

fn clip(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}...", flat.chars().take(max).collect::<String>())
    }
}

pub fn digest(list: &[Session]) -> String {
    let mut out = String::new();
    for (i, s) in list.iter().enumerate() {
        let tools: Vec<String> = {
            let mut t: Vec<(&String, &usize)> = s.tools.iter().collect();
            t.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            t.iter().take(6).map(|(k, v)| format!("{} {}", k, v)).collect()
        };
        out.push_str(&format!(
            "Session {} [{}] ({} to {}): {} user messages, {} tool calls ({}), {} interrupts\n",
            i + 1,
            s.tool.label(),
            s.start.chars().take(16).collect::<String>(),
            s.end.chars().take(16).collect::<String>(),
            s.messages.len(),
            s.tool_calls,
            tools.join(", "),
            s.interrupts
        ));
        for m in s.messages.iter().take(40) {
            out.push_str(&format!("  > {}\n", clip(m, 280)));
        }
        if s.messages.len() > 40 {
            out.push_str(&format!("  ({} more messages not shown)\n", s.messages.len() - 40));
        }
    }
    out
}
