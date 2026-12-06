use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

pub struct Session {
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
}

const SKIP_PREFIX: [&str; 9] = [
    "<system-reminder>",
    "<command-",
    "<local-command",
    "<task-notification>",
    "<bash-",
    "[Image",
    "Caveat:",
    "<user-prompt-submit-hook>",
    "This session is being continued",
];

fn transcripts(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "jsonl").unwrap_or(false))
        .filter_map(|p| fs::metadata(&p).and_then(|m| m.modified()).ok().map(|t| (t, p)))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().map(|(_, p)| p).collect()
}

fn texts(content: &Value) -> Vec<String> {
    match content {
        Value::String(s) => vec![s.clone()],
        Value::Array(items) => items
            .iter()
            .filter(|i| i["type"] == "text")
            .filter_map(|i| i["text"].as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

fn read(path: &Path) -> Option<Session> {
    let file = fs::File::open(path).ok()?;
    let mut s = Session { start: String::new(), end: String::new(), messages: Vec::new(), tools: BTreeMap::new(), tool_calls: 0, interrupts: 0 };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if !(line.contains("\"type\":\"user\"") || line.contains("\"type\":\"assistant\"")) {
            continue;
        }
        let Ok(j) = serde_json::from_str::<Value>(&line) else { continue };
        if j["isSidechain"] == true {
            continue;
        }
        let kind = j["type"].as_str().unwrap_or("");
        if kind != "user" && kind != "assistant" {
            continue;
        }
        if let Some(t) = j["timestamp"].as_str() {
            if s.start.is_empty() {
                s.start = t.to_string();
            }
            s.end = t.to_string();
        }
        let content = &j["message"]["content"];
        if kind == "assistant" {
            if let Some(items) = content.as_array() {
                for name in items.iter().filter(|i| i["type"] == "tool_use").filter_map(|i| i["name"].as_str()) {
                    *s.tools.entry(name.to_string()).or_default() += 1;
                    s.tool_calls += 1;
                }
            }
            continue;
        }
        if j["isMeta"] == true {
            continue;
        }
        for t in texts(content) {
            let t = t.trim();
            if t.starts_with("[Request interrupted by user") {
                s.interrupts += 1;
            } else if !t.is_empty() && !SKIP_PREFIX.iter().any(|p| t.starts_with(p)) {
                s.messages.push(t.to_string());
            }
        }
    }
    (!s.start.is_empty()).then_some(s)
}

pub fn recent(dir: Option<&Path>, limit: usize) -> Vec<Session> {
    let Some(dir) = dir else { return Vec::new() };
    transcripts(dir).iter().filter_map(|p| read(p)).filter(|s| !s.messages.is_empty()).take(limit).collect()
}

fn day(ts: &str) -> String {
    ts.chars().take(10).collect()
}

pub fn stats(list: &[Session]) -> Stats {
    let mut tools: BTreeMap<String, usize> = BTreeMap::new();
    let mut st = Stats { sessions: list.len(), ..Default::default() };
    let mut chars = 0;
    for s in list {
        st.messages += s.messages.len();
        st.tool_calls += s.tool_calls;
        st.interrupts += s.interrupts;
        chars += s.messages.iter().map(|m| m.chars().count()).sum::<usize>();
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
            t.sort_by(|a, b| b.1.cmp(a.1));
            t.iter().take(6).map(|(k, v)| format!("{} {}", k, v)).collect()
        };
        out.push_str(&format!(
            "Session {} ({} to {}): {} user messages, {} tool calls ({}), {} interrupts\n",
            i + 1,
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
