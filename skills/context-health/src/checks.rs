use crate::scan;
use crate::scope::{labels, Doc, Group, Scope, Tool, Walk};
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Serialize, Clone, Debug)]
pub struct Finding {
    pub kind: &'static str,
    pub file: String,
    pub line: usize,
    pub target: String,
    pub message: String,
    pub counted: bool,
    pub tool: String,
}

impl Finding {
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.kind, self.file, self.target)
    }
}

const EXT: &str = "md|mdx|txt|json|jsonl|jsonc|yaml|yml|toml|ini|cfg|conf|env|py|rs|js|mjs|cjs|ts|tsx|jsx|sh|bash|ps1|psm1|bat|cmd|html|htm|css|scss|csv|tsv|sql|go|java|kt|rb|php|c|h|cc|cpp|hpp|cs|swift|xml|lock|pdf|docx|xlsx|pptx|hwp|hwpx|png|jpg|jpeg|gif|svg|ipynb|db|sqlite";
const SCRIPT_EXT: [&str; 12] = ["py", "sh", "bash", "ps1", "js", "mjs", "cjs", "ts", "exe", "cmd", "bat", "rb"];
const MIRRORS: [&str; 3] = ["claude.md", "agents.md", "gemini.md"];

fn rx(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("pattern"))
}

fn link_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r#"!?\[[^\]]*\]\(\s*(<[^>]+>|[^)\s]+)(?:\s+"[^"]*")?\s*\)"#)
}

fn import_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?:^|[\s(])@(\S+)")
}

fn history_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)\b(removed|deleted|renamed|moved|deprecated|legacy|formerly|no longer|used to|replaced|obsolete|archived|written|writes to|creates|created|generates|generated|saved to|saves to)\b|옛|지웠|지운|삭제|옮겼|옮긴|없어졌|없앴|폐기|대체됨|대체했|이관|쓰고|쓴다|만든다|만들고|만들어|생성|저장")
}

fn placeholder_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)[*?<>{}\[\]$%|]|yyyy|nnnn|mm-dd|\.\.\.|…|xxx")
}

fn url_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)^(?:[a-z][a-z0-9+.\-]+:|www\.)|://")
}

fn drive_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^[A-Za-z]:[\\/]")
}

fn ext_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, &format!(r"(?i)\.(?:{})$", EXT))
}

fn abs_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, &format!(r#"(?i)(?:^|[\s(])((?:[A-Za-z]:\\|~/)[^\s`"'<>|*?()]+?\.(?:{}))(?:[\s).,;:]|$)"#, EXT))
}

fn line_suffix_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r":\d+(?::\d+)?$|#[^/\\]*$")
}

fn checkbox_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^\s*(?:[-*+]|\d+[.)])\s+\[ \]\s")
}

fn deadline_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)(?:\b(?:due|deadline|by|until|before)\b|\x{1F4C5}|\x{23F3}|까지|마감|기한)\s*:{0,2}\s*(20\d\d)-(\d\d)-(\d\d)\b|\b(20\d\d)-(\d\d)-(\d\d)\s*(?:까지|마감|기한)")
}

pub fn display(scope: &Scope, p: &Path) -> String {
    if let Ok(r) = p.strip_prefix(&scope.root) {
        return slash(r);
    }
    if let Some(m) = &scope.memory_dir {
        if let Ok(r) = p.strip_prefix(m) {
            return format!("memory/{}", slash(r));
        }
        if let Some(Ok(r)) = m.parent().map(|d| p.strip_prefix(d)) {
            return format!("project-sessions/{}", slash(r));
        }
    }
    if let Ok(r) = p.strip_prefix(&scope.claude) {
        if scope.claude != scope.home.join(".claude") {
            return format!("$CLAUDE_CONFIG_DIR/{}", slash(r));
        }
    }
    if let Ok(r) = p.strip_prefix(&scope.codex) {
        if scope.codex != scope.home.join(".codex") {
            return format!("$CODEX_HOME/{}", slash(r));
        }
    }
    if let Ok(r) = p.strip_prefix(&scope.home) {
        return format!("~/{}", slash(r));
    }
    slash(p)
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn expand(scope: &Scope, t: &str) -> String {
    let root = scope.root.to_string_lossy();
    let home = scope.home.to_string_lossy();
    let mut s = t
        .replace("${CLAUDE_PROJECT_DIR}", &root)
        .replace("$CLAUDE_PROJECT_DIR", &root)
        .replace("%CLAUDE_PROJECT_DIR%", &root)
        .replace("${GEMINI_PROJECT_DIR}", &root)
        .replace("$GEMINI_PROJECT_DIR", &root)
        .replace("${HOME}", &home)
        .replace("$HOME", &home)
        .replace("%USERPROFILE%", &home);
    if s == "~" || s.starts_with("~/") || s.starts_with("~\\") {
        s = format!("{}{}", home, &s[1..]);
    }
    s
}

fn is_absolute(t: &str) -> bool {
    Path::new(t).is_absolute() || drive_re().is_match(t)
}

fn exists(p: &Path) -> bool {
    p.exists()
}

enum Verdict {
    Found,
    Skip,
    Missing(bool),
}

fn bases(scope: &Scope, doc: &Doc) -> Vec<PathBuf> {
    let dir = doc.path.parent().map(Path::to_path_buf).unwrap_or_else(|| scope.root.clone());
    if doc.user {
        vec![dir, scope.claude.clone(), scope.codex.clone(), scope.gemini.clone(), scope.home.clone()]
    } else {
        vec![dir, scope.root.clone()]
    }
}

fn ignored(scope: &Scope, rel: &str) -> bool {
    if rel.contains("..") {
        return false;
    }
    let gi = &scope.gitignore;
    let clean = rel.trim_start_matches("./").trim_end_matches(['/', '\\']);
    if clean.is_empty() {
        return false;
    }
    gi.matched_path_or_any_parents(clean, rel.ends_with('/') || rel.ends_with('\\')).is_ignore()
}

fn anchored(scope: &Scope, p: &Path) -> bool {
    match p.ancestors().skip(1).find(|a| a.is_dir()) {
        Some(a) => a.parent().is_some() && !crate::scope::same(a, &scope.home),
        None => false,
    }
}

fn known_tail(index: &[String], e: &str) -> bool {
    let t = e.trim_start_matches("./").replace('\\', "/").to_lowercase();
    if t.starts_with("../") || !t.contains('/') {
        return false;
    }
    let tail = format!("/{}", t.trim_end_matches('/'));
    index.iter().any(|f| f.ends_with(&tail) || f.contains(&format!("{}/", tail)))
}

fn judge(scope: &Scope, doc: &Doc, t: &str) -> Verdict {
    let e = expand(scope, t);
    let folder = e.ends_with('/') || e.ends_with('\\');
    if is_absolute(&e) {
        let p = Path::new(&e);
        return if exists(p) {
            Verdict::Found
        } else {
            Verdict::Missing(!folder && anchored(scope, p))
        };
    }
    if e.starts_with('/') || e.starts_with('\\') {
        let p = scope.root.join(e.trim_start_matches(['/', '\\']));
        return if exists(&p) { Verdict::Found } else { Verdict::Missing(false) };
    }
    let bs = bases(scope, doc);
    if bs.iter().any(|b| exists(&b.join(&e))) {
        return Verdict::Found;
    }
    let skip = if doc.user { known_tail(&scope.skill_files, &e) } else { ignored(scope, &e) || known_tail(&scope.files, &e) };
    if skip {
        return Verdict::Skip;
    }
    if folder {
        return Verdict::Missing(false);
    }
    let rel = Path::new(e.trim_end_matches(['/', '\\']));
    let parent = rel.parent().filter(|p| !p.as_os_str().is_empty());
    let explicit = e.starts_with("./") || e.starts_with("../") || e.starts_with(".\\") || e.starts_with("..\\");
    let counted = match parent {
        Some(p) if explicit || doc.user => bs[0].join(p).is_dir(),
        Some(p) if p != Path::new(".") => bs.iter().any(|b| b.join(p).is_dir()),
        _ => false,
    };
    Verdict::Missing(counted)
}

fn clean_ref(t: &str) -> String {
    let t = t.trim().trim_end_matches(['.', ',', ';', ')']);
    let t = line_suffix_re().replace(t, "").to_string();
    match t.strip_suffix('\\') {
        Some(s) if ext_re().is_match(s) => s.to_string(),
        _ => t,
    }
}

fn path_like(t: &str) -> bool {
    let core = t.trim_end_matches(['/', '\\']);
    if t.len() < 3 || t.starts_with('-') || url_re().is_match(t) || !(core.contains('/') || core.contains('\\')) {
        return false;
    }
    if t.chars().any(|c| matches!(c, '=' | '(' | ')' | ',' | ';' | '"' | '\'' | '@' | '#' | '!')) {
        return false;
    }
    let colon_ok = t.match_indices(':').all(|(i, _)| i == 1 && drive_re().is_match(t));
    if !colon_ok || placeholder_re().is_match(t) {
        return false;
    }
    if t.chars().any(char::is_whitespace) && !(drive_re().is_match(t) || t.starts_with("~/")) {
        return false;
    }
    t.ends_with('/') || t.ends_with('\\') || ext_re().is_match(t)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn finding(scope: &Scope, doc: &Doc, kind: &'static str, line: usize, target: &str, message: String, counted: bool) -> Finding {
    Finding { kind, file: display(scope, &doc.path), line, target: target.to_string(), message, counted, tool: labels(&doc.tools) }
}

pub fn references(scope: &Scope) -> Vec<Finding> {
    let mut out = Vec::new();
    for doc in &scope.docs {
        let dir = doc.path.parent().map(Path::to_path_buf).unwrap_or_else(|| scope.root.clone());
        let mut seen: HashSet<(&'static str, String)> = HashSet::new();
        let lines = scan::lines(&doc.text);
        for (i, line) in lines.iter().enumerate() {
            let before = i.checked_sub(1).map(|j| &lines[j]).filter(|p| p.no + 1 == line.no && !p.raw.trim().is_empty() && !p.raw.trim_end().ends_with(['.', '!', '?', ':', '|']));
            if history_re().is_match(&line.raw) || before.map(|p| history_re().is_match(&p.raw)).unwrap_or(false) {
                continue;
            }
            for c in link_re().captures_iter(&line.plain) {
                let raw = c[1].trim_start_matches('<').trim_end_matches('>');
                if url_re().is_match(raw) && !drive_re().is_match(raw) || raw.starts_with('#') {
                    continue;
                }
                let t = percent_decode(raw.split(['#', '?']).next().unwrap_or(""));
                if t.is_empty() || placeholder_re().is_match(&t) {
                    continue;
                }
                let e = expand(scope, &t);
                let (p, counted) = if is_absolute(&e) {
                    (PathBuf::from(&e), true)
                } else if let Some(r) = e.strip_prefix('/') {
                    let first = r.split('/').next().unwrap_or("");
                    (scope.root.join(r), !doc.user && !first.is_empty() && scope.root.join(first).exists())
                } else {
                    (dir.join(&e), true)
                };
                if !exists(&p) && seen.insert(("link", t.clone())) {
                    out.push(finding(scope, doc, "link", line.no, &t, format!("markdown link points to a missing file: {}", t), counted));
                }
            }
            if doc.imports {
                for c in import_re().captures_iter(&line.plain) {
                    let t = c[1].trim_end_matches(['.', ',', ';', ':', ')']).to_string();
                    let shaped = t.starts_with("~/") || t.starts_with("./") || t.starts_with("../") || t.starts_with('/') || drive_re().is_match(&t) || ext_re().is_match(&t);
                    if !shaped || t.contains('@') || placeholder_re().is_match(&t) || url_re().is_match(&t) && !drive_re().is_match(&t) {
                        continue;
                    }
                    let e = expand(scope, &t);
                    let p = if is_absolute(&e) { PathBuf::from(&e) } else { dir.join(&e) };
                    if !exists(&p) && seen.insert(("import", t.clone())) {
                        out.push(finding(scope, doc, "import", line.no, &format!("@{}", t), format!("@import points to a missing file: {}", t), true));
                    }
                }
            }
            let mut refs: Vec<String> = Vec::new();
            for s in &line.spans {
                let t = clean_ref(s);
                if path_like(&t) {
                    refs.push(t);
                }
            }
            for c in abs_re().captures_iter(&line.plain) {
                refs.push(clean_ref(&c[1]));
            }
            for t in refs {
                if seen.contains(&("path", t.clone())) {
                    continue;
                }
                if let Verdict::Missing(counted) = judge(scope, doc, &t) {
                    seen.insert(("path", t.clone()));
                    let what = if t.ends_with('/') || t.ends_with('\\') { "folder" } else { "file" };
                    out.push(finding(scope, doc, "path", line.no, &t, format!("{} named in the text does not exist: {}", what, t), counted));
                }
            }
        }
    }
    out
}

fn norm_line(s: &str) -> String {
    let kept: String = s.chars().filter(|c| !matches!(c, '*' | '`' | '>' | '#' | '-' | '|' | '_')).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn mirror_group(docs: &[&Doc]) -> bool {
    let dir = docs[0].path.parent();
    docs.iter().all(|d| {
        d.path.parent() == dir && MIRRORS.contains(&d.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default().as_str())
    })
}

fn tool_copy_pair(a: &Doc, b: &Doc) -> bool {
    if !(a.instruction && b.instruction) || a.tools == b.tools || a.tools.is_empty() || b.tools.is_empty() {
        return false;
    }
    a.path.parent() == b.path.parent() || (a.user && b.user)
}

fn drift(scope: &Scope) -> (Vec<Finding>, HashSet<(usize, usize)>) {
    let mut out = Vec::new();
    let mut pairs = HashSet::new();
    let sets: Vec<HashSet<String>> = scope
        .docs
        .iter()
        .map(|d| scan::lines(&d.text).iter().map(|l| norm_line(&l.raw)).filter(|l| l.chars().count() >= 20).collect())
        .collect();
    for a in 0..scope.docs.len() {
        for b in a + 1..scope.docs.len() {
            let (da, db) = (&scope.docs[a], &scope.docs[b]);
            if !tool_copy_pair(da, db) || da.text.trim() == db.text.trim() {
                continue;
            }
            let shared = sets[a].intersection(&sets[b]).count();
            let small = sets[a].len().min(sets[b].len());
            if small >= 5 && shared * 2 >= small {
                let only_a = sets[a].difference(&sets[b]).count();
                let only_b = sets[b].difference(&sets[a]).count();
                let other = display(scope, &db.path);
                pairs.insert((a, b));
                out.push(finding(
                    scope,
                    da,
                    "drift",
                    1,
                    &other,
                    format!("copy of the same instructions for another tool ({}) differs: {} lines only here, {} only in {}", labels(&db.tools), only_a, only_b, other),
                    true,
                ));
            }
        }
    }
    (out, pairs)
}

pub fn duplicates(scope: &Scope) -> Vec<Finding> {
    let (mut out, drifted) = drift(scope);
    let mut by_text: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, d) in scope.docs.iter().enumerate() {
        if d.text.trim().len() >= 200 {
            by_text.entry(d.text.trim()).or_default().push(i);
        }
    }
    for idx in by_text.values().filter(|v| v.len() > 1) {
        let docs: Vec<&Doc> = idx.iter().map(|i| &scope.docs[*i]).collect();
        if mirror_group(&docs) {
            continue;
        }
        let others: Vec<String> = docs[1..].iter().map(|d| display(scope, &d.path)).collect();
        out.push(finding(scope, docs[0], "duplicate", 1, &others.join(", "), format!("same content as {}", others.join(", ")), true));
    }
    let same_files: HashSet<usize> = by_text.values().filter(|v| v.len() > 1).flatten().copied().collect();
    let mut lines: HashMap<String, HashSet<usize>> = HashMap::new();
    for (i, d) in scope.docs.iter().enumerate() {
        for l in scan::lines(&d.text) {
            let n = norm_line(&l.raw);
            if n.chars().count() >= 100 {
                lines.entry(n).or_default().insert(i);
            }
        }
    }
    let mut pairs: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for set in lines.values() {
        if set.len() < 2 || set.len() > 4 {
            continue;
        }
        let mut v: Vec<usize> = set.iter().copied().collect();
        v.sort();
        for a in 0..v.len() {
            for b in a + 1..v.len() {
                if !(same_files.contains(&v[a]) && same_files.contains(&v[b])) && !drifted.contains(&(v[a], v[b])) {
                    *pairs.entry((v[a], v[b])).or_default() += 1;
                }
            }
        }
    }
    for ((a, b), n) in pairs {
        if n >= 3 {
            let other = display(scope, &scope.docs[b].path);
            out.push(finding(scope, &scope.docs[a], "duplicate", 1, &other, format!("{} long lines (100+ characters) also appear in {}", n, other), true));
        }
    }
    out
}

pub type Day = (i32, u32, u32);

pub fn overdue(scope: &Scope, today: Day) -> Vec<Finding> {
    let mut out = Vec::new();
    for doc in &scope.docs {
        if doc.group == Group::Memory && doc.path.file_name().map(|n| n == "MEMORY.md").unwrap_or(false) {
            continue;
        }
        for line in scan::lines(&doc.text) {
            if !checkbox_re().is_match(&line.raw) {
                continue;
            }
            let mut latest: Option<Day> = None;
            for c in deadline_re().captures_iter(&line.plain) {
                let g = |a: usize, b: usize| c.get(a).or_else(|| c.get(b)).map(|m| m.as_str().parse::<u32>().unwrap_or(0)).unwrap_or(0);
                let d = (g(1, 4) as i32, g(2, 5), g(3, 6));
                if (1..=12).contains(&d.1) && (1..=31).contains(&d.2) && latest.map(|x| d > x).unwrap_or(true) {
                    latest = Some(d);
                }
            }
            if let Some(d) = latest.filter(|d| *d < today) {
                let s = format!("{:04}-{:02}-{:02}", d.0, d.1, d.2);
                out.push(finding(scope, doc, "overdue", line.no, &s, format!("open task is past its due date {}", s), true));
            }
        }
    }
    out
}

fn shell_words(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in cmd.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                any = true;
            }
            None if c.is_whitespace() || matches!(c, ';' | '&' | '|') => {
                if !cur.is_empty() || any {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn line_of(text: &str, needle: &str) -> usize {
    text.find(needle).map(|i| text[..i].matches('\n').count() + 1).unwrap_or(0)
}

fn collect(v: &serde_json::Value, event: &str, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(m) => {
            for key in ["command", "commandWindows", "command_windows"] {
                if let Some(c) = m.get(key).and_then(|c| c.as_str()) {
                    out.push((event.to_string(), c.to_string()));
                }
            }
            for (k, x) in m {
                if x.is_object() || x.is_array() {
                    let next = if k.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false) { k.as_str() } else { event };
                    collect(x, next, out);
                }
            }
        }
        serde_json::Value::Array(a) => {
            for x in a {
                collect(x, event, out);
            }
        }
        _ => {}
    }
}

fn commands(v: &serde_json::Value, walk: Walk) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match walk {
        Walk::Whole => collect(v, "hook", &mut out),
        Walk::Hooks | Walk::HooksAndStatus => {
            if let Some(h) = v.get("hooks") {
                collect(h, "hook", &mut out);
            }
        }
        Walk::Nothing => {}
    }
    if walk == Walk::HooksAndStatus {
        if let Some(c) = v.get("statusLine").and_then(|s| s.get("command")).and_then(|c| c.as_str()) {
            out.push(("statusLine".to_string(), c.to_string()));
        }
    }
    out
}

pub fn hook_list(scope: &Scope) -> Vec<(Tool, String, String, String)> {
    let mut out = Vec::new();
    for st in &scope.settings {
        if let Ok(v) = parse(&st.path, st.toml) {
            for (event, cmd) in commands(&v, st.walk) {
                out.push((st.tool, display(scope, &st.path), event, cmd));
            }
        }
    }
    out
}

fn parse(path: &Path, toml: bool) -> Result<serde_json::Value, (usize, String)> {
    let text = crate::scope::read_text(path).map_err(|e| (0, format!("cannot read settings file: {}", e)))?;
    if toml {
        toml::from_str::<serde_json::Value>(&text).map_err(|e| {
            let line = e.span().map(|r| text[..r.start.min(text.len())].matches('\n').count() + 1).unwrap_or(0);
            (line, format!("settings file is not valid TOML: {}", e.message()))
        })
    } else {
        serde_json::from_str(&text).map_err(|e| (e.line(), format!("settings file is not valid JSON: {}", e)))
    }
}

pub fn hooks(scope: &Scope) -> (Vec<Finding>, usize) {
    let mut out = Vec::new();
    let mut checked = 0;
    for st in &scope.settings {
        let file = display(scope, &st.path);
        let tool = st.tool.label().to_string();
        let v = match parse(&st.path, st.toml) {
            Ok(v) => v,
            Err((line, message)) => {
                out.push(Finding { kind: "settings", file, line, target: String::new(), message, counted: true, tool });
                continue;
            }
        };
        let text = crate::scope::read_text(&st.path).unwrap_or_default();
        let mut seen = HashSet::new();
        for (event, cmd) in commands(&v, st.walk) {
            checked += 1;
            for w in shell_words(&cmd) {
                let e = expand(scope, &w);
                let lower = e.to_lowercase();
                let script = SCRIPT_EXT.iter().any(|x| lower.ends_with(&format!(".{}", x))) && (e.contains('/') || e.contains('\\'));
                if !script || e.contains('$') || e.contains('%') || e.contains('*') {
                    continue;
                }
                let (p, counted) = if is_absolute(&e) { (PathBuf::from(&e), true) } else { (scope.root.join(&e), !st.user) };
                if !exists(&p) && seen.insert(w.clone()) {
                    let name = Path::new(&w).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    out.push(Finding {
                        kind: "hook",
                        file: file.clone(),
                        line: line_of(&text, &name),
                        target: w.clone(),
                        message: format!("{} hook runs a file that does not exist: {}", event, w),
                        counted,
                        tool: tool.clone(),
                    });
                }
            }
        }
    }
    (out, checked)
}

const TRIGGERS: [&str; 4] = ["always_on", "model_decision", "glob", "manual"];

pub fn formats(scope: &Scope) -> Vec<Finding> {
    let mut out = Vec::new();
    for doc in &scope.docs {
        if doc.rule_file {
            let problem = if !crate::scope::has_front(&doc.text) {
                Some("Antigravity skips this rule: it has no frontmatter (--- trigger: ... ---)".to_string())
            } else {
                match crate::scope::front_value(&doc.text, "trigger") {
                    None => Some("Antigravity skips this rule: the frontmatter has no trigger".to_string()),
                    Some(t) if !TRIGGERS.contains(&t.as_str()) => Some(format!("Antigravity skips this rule: unknown trigger {}", t)),
                    Some(t) if t == "model_decision" && crate::scope::front_value(&doc.text, "description").map(|d| d.is_empty()).unwrap_or(true) => {
                        Some("Antigravity rule with trigger model_decision needs a description".to_string())
                    }
                    Some(t) if t == "glob" && crate::scope::front_value(&doc.text, "globs").or_else(|| crate::scope::front_value(&doc.text, "glob")).map(|d| d.is_empty()).unwrap_or(true) => {
                        Some("Antigravity rule with trigger glob needs globs".to_string())
                    }
                    _ => None,
                }
            };
            if let Some(m) = problem {
                out.push(Finding { kind: "format", file: display(scope, &doc.path), line: 1, target: "frontmatter".into(), message: m, counted: true, tool: Tool::Antigravity.label().into() });
            }
        }
        let bytes = doc.text.len();
        if doc.tools.contains(&Tool::Codex) && doc.instruction && bytes > scope.codex_limit {
            out.push(Finding {
                kind: "size",
                file: display(scope, &doc.path),
                line: 0,
                target: "codex".into(),
                message: format!("{} bytes; Codex reads at most {} bytes of instruction files (project_doc_max_bytes)", bytes, scope.codex_limit),
                counted: true,
                tool: Tool::Codex.label().into(),
            });
        }
        if doc.tools.contains(&Tool::Antigravity) && (doc.instruction || doc.rule_file) && bytes > 24_000 {
            out.push(Finding {
                kind: "size",
                file: display(scope, &doc.path),
                line: 0,
                target: "antigravity".into(),
                message: format!("{} bytes; Antigravity reads at most 24000 bytes of a rule file", bytes),
                counted: true,
                tool: Tool::Antigravity.label().into(),
            });
        }
    }
    out
}
