use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Rules,
    Memory,
    Tasks,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Rules => "rules",
            Group::Memory => "memory",
            Group::Tasks => "tasks",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum User {
    None,
    Core,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Tool {
    Claude,
    Codex,
    Gemini,
    Antigravity,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Claude, Tool::Codex, Tool::Gemini, Tool::Antigravity];

    pub fn key(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::Gemini => "gemini",
            Tool::Antigravity => "antigravity",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tool::Claude => "Claude Code",
            Tool::Codex => "Codex",
            Tool::Gemini => "Gemini CLI",
            Tool::Antigravity => "Antigravity",
        }
    }

    pub fn parse(s: &str) -> Option<Tool> {
        Tool::ALL.iter().copied().find(|t| t.key() == s.trim().to_lowercase())
    }
}

pub fn labels(tools: &[Tool]) -> String {
    tools.iter().map(|t| t.label()).collect::<Vec<_>>().join(", ")
}

pub struct Doc {
    pub path: PathBuf,
    pub group: Group,
    pub user: bool,
    pub text: String,
    pub tools: Vec<Tool>,
    pub imports: bool,
    pub rule_file: bool,
    pub start: bool,
    pub instruction: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Walk {
    HooksAndStatus,
    Hooks,
    Whole,
    Nothing,
}

pub struct Settings {
    pub path: PathBuf,
    pub user: bool,
    pub tool: Tool,
    pub toml: bool,
    pub walk: Walk,
}

pub struct Homes {
    pub home: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub gemini: PathBuf,
}

pub struct Scope {
    pub root: PathBuf,
    pub home: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub gemini: PathBuf,
    pub tools: Vec<Tool>,
    pub docs: Vec<Doc>,
    pub settings: Vec<Settings>,
    pub memory_dir: Option<PathBuf>,
    pub unreadable: Vec<(PathBuf, String)>,
    pub gitignore: ignore::gitignore::Gitignore,
    pub files: Vec<String>,
    pub skill_files: Vec<String>,
    pub codex_limit: usize,
    pub parents: Vec<PathBuf>,
}

const SKIP_DIRS: [&str; 4] = [".git", "node_modules", ".venv", "__pycache__"];
const TASK_NAMES: [&str; 4] = ["todo.md", "tasks.md", "status.md", "roadmap.md"];
const MAX_INDEX: usize = 200_000;

fn file_index(base: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if out.len() >= MAX_INDEX {
            return;
        }
        let p = e.path();
        let n = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if depth > 0 && !SKIP_DIRS.contains(&n.as_str()) {
                file_index(base, &p, depth - 1, out);
            }
        } else if let Ok(r) = p.strip_prefix(base) {
            out.push(format!("/{}", r.to_string_lossy().replace('\\', "/").to_lowercase()));
        }
    }
}

pub fn encode_project(root: &Path) -> String {
    root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn md_files(dir: &Path, deep: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else { return out };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if deep {
                out.extend(md_files(&p, true));
            }
        } else if p.extension().map(|e| e.eq_ignore_ascii_case("md")).unwrap_or(false) {
            out.push(p);
        }
    }
    out
}

fn skill_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else { return out };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let s = p.join("SKILL.md");
        if s.is_file() {
            out.push(s);
        }
    }
    out
}

pub fn find_project_dir(claude: &Path, root: &Path) -> Option<PathBuf> {
    let want = encode_project(root);
    let projects = claude.join("projects");
    let exact = projects.join(&want);
    if exact.is_dir() {
        return Some(exact);
    }
    let rd = fs::read_dir(&projects).ok()?;
    rd.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&want)).map(|e| e.path())
}

fn find_memory(claude: &Path, root: &Path) -> Option<PathBuf> {
    find_project_dir(claude, root).map(|d| d.join("memory")).filter(|m| m.is_dir())
}

pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).replace("\r\n", "\n"))
}

pub fn same(a: &Path, b: &Path) -> bool {
    norm(a) == norm(b)
}

pub fn real(p: &Path) -> String {
    let full = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    norm(&full).trim_start_matches("//?/").to_string()
}

pub fn norm(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().replace('\\', "/").trim_end_matches('/').to_string()
}

fn has(tools: &[Tool], t: Tool) -> bool {
    tools.contains(&t)
}

fn pick(selected: &[Tool], wanted: &[Tool]) -> Vec<Tool> {
    wanted.iter().copied().filter(|t| selected.contains(t)).collect()
}

fn codex_config(codex: &Path) -> (Vec<String>, usize) {
    let Ok(text) = read_text(&codex.join("config.toml")) else { return (Vec::new(), 32 * 1024) };
    let Ok(v) = toml::from_str::<toml::Value>(&text) else { return (Vec::new(), 32 * 1024) };
    let names = v
        .get("project_doc_fallback_filenames")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str()).map(|s| s.to_lowercase()).collect())
        .unwrap_or_default();
    let limit = v.get("project_doc_max_bytes").and_then(|x| x.as_integer()).filter(|n| *n > 0).map(|n| n as usize).unwrap_or(32 * 1024);
    (names, limit)
}

fn gemini_names(gemini: &Path, root: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for p in [root.join(".gemini").join("settings.json"), gemini.join("settings.json")] {
        let Ok(text) = read_text(&p) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        match v.get("context").and_then(|c| c.get("fileName")) {
            Some(serde_json::Value::String(s)) => names.push(s.to_lowercase()),
            Some(serde_json::Value::Array(a)) => names.extend(a.iter().filter_map(|s| s.as_str()).map(|s| s.to_lowercase())),
            _ => {}
        }
        if !names.is_empty() {
            break;
        }
    }
    if names.is_empty() {
        names.push("gemini.md".into());
    }
    names
}

pub fn detect(root: &Path, h: &Homes) -> Vec<Tool> {
    let mut out = Vec::new();
    if h.claude.is_dir() || root.join("CLAUDE.md").is_file() || root.join(".claude").is_dir() {
        out.push(Tool::Claude);
    }
    if h.codex.is_dir() || root.join(".codex").is_dir() {
        out.push(Tool::Codex);
    }
    if h.gemini.join("settings.json").is_file() || h.gemini.join("tmp").is_dir() || root.join(".gemini").is_dir() {
        out.push(Tool::Gemini);
    }
    let ag = ["antigravity", "antigravity-cli", "antigravity-ide", "config"].iter().any(|d| h.gemini.join(d).is_dir());
    if ag || root.join(".agents").is_dir() || root.join(".agent").is_dir() {
        out.push(Tool::Antigravity);
    }
    out
}

fn above(root: &Path) -> impl Iterator<Item = &Path> {
    root.ancestors().skip(1).filter(|d| d.parent().is_some())
}

fn up_to_marker<'a>(root: &'a Path, home: &Path, markers: &[String], home_ends: bool) -> Vec<&'a Path> {
    if markers.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for d in std::iter::once(root).chain(above(root)) {
        if home_ends && same(d, home) {
            return out;
        }
        if d != root {
            out.push(d);
        }
        if markers.iter().any(|m| d.join(m).exists()) {
            return out;
        }
    }
    Vec::new()
}

fn gemini_markers(gemini: &Path, root: &Path) -> Vec<String> {
    for p in [root.join(".gemini").join("settings.json"), gemini.join("settings.json")] {
        let value = read_text(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        if let Some(a) = value.as_ref().and_then(|v| v.get("context")?.get("memoryBoundaryMarkers")?.as_array()) {
            return a.iter().filter_map(|s| s.as_str()).map(String::from).collect();
        }
    }
    vec![".git".into()]
}

fn claude_excludes(claude: &Path, root: &Path) -> globset::GlobSet {
    let mut set = globset::GlobSetBuilder::new();
    for dir in [claude.to_path_buf(), root.join(".claude")] {
        for name in ["settings.json", "settings.local.json"] {
            let value = read_text(&dir.join(name)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
            for g in value.as_ref().and_then(|v| v.get("claudeMdExcludes")?.as_array()).into_iter().flatten().filter_map(|s| s.as_str()) {
                if let Ok(glob) = globset::GlobBuilder::new(&g.replace('\\', "/")).case_insensitive(true).build() {
                    set.add(glob);
                }
            }
        }
    }
    set.build().unwrap_or_else(|_| globset::GlobSet::empty())
}

#[derive(Clone, Copy, PartialEq)]
enum AgentsFile {
    Never,
    Alone,
    Always,
}

fn claude_agents_file(root: &Path, home: &Path, claude: &Path) -> AgentsFile {
    let value = read_text(&claude.join("settings.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let text = value.map(|v| ["cc-plugin-agents-md@builtin", "agents-md@builtin"].map(|id| v["pluginConfigs"][id].to_string()).concat()).unwrap_or_default();
    if text.contains("\"claude-md-and-agents-md\"") {
        return AgentsFile::Always;
    }
    if text.contains("\"claude-md\"") || text.contains("\"managed-only\"") {
        return AgentsFile::Never;
    }
    let own = std::iter::once(root).chain(above(root)).any(|d| has_claude_file(d, home, claude));
    if own { AgentsFile::Never } else { AgentsFile::Alone }
}

fn is_config(base: &Path, home: &Path, claude: &Path) -> bool {
    same(base, claude) || same(base, &home.join(".claude")) || base.join("projects").is_dir()
}

fn has_claude_file(dir: &Path, home: &Path, claude: &Path) -> bool {
    let base = dir.join(".claude");
    dir.join("CLAUDE.md").is_file() || dir.join("CLAUDE.local.md").is_file() || !is_config(&base, home, claude) && base.join("CLAUDE.md").is_file()
}

fn claude_reads_agents(mode: AgentsFile, file: &Path, home: &Path, claude: &Path) -> bool {
    let Some(dir) = file.parent() else { return false };
    let dir = if lower_name(dir) == ".claude" { dir.parent().unwrap_or(dir) } else { dir };
    if file.components().any(|c| c.as_os_str() == ".agents") {
        return false;
    }
    match mode {
        AgentsFile::Never => false,
        AgentsFile::Always => true,
        AgentsFile::Alone => !has_claude_file(dir, home, claude),
    }
}

fn named_in(dir: &Path, names: &[String]) -> Option<PathBuf> {
    let present: Vec<PathBuf> = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    names.iter().find_map(|n| present.iter().find(|p| lower_name(p) == *n).cloned())
}

fn parent_picks(root: &Path, home: &Path, claude: &Path, gemini: &Path, tools: &[Tool], fallback: &[String], gnames: &[String], agents: AgentsFile) -> Vec<Pick> {
    let mut out = Vec::new();
    let instruction = |path: PathBuf, tool: Tool, imports: bool| Pick { imports, start: true, instruction: true, ..rule(path, false, vec![tool]) };
    if has(tools, Tool::Claude) {
        for d in above(root) {
            for p in [d.join("CLAUDE.md"), d.join("CLAUDE.local.md")] {
                if p.is_file() {
                    out.push(instruction(p, Tool::Claude, true));
                }
            }
            let base = d.join(".claude");
            if agents != AgentsFile::Never && d.join("AGENTS.md").is_file() {
                out.push(instruction(d.join("AGENTS.md"), Tool::Claude, true));
            }
            if same(&base, claude) {
                continue;
            }
            if agents != AgentsFile::Never && base.join("AGENTS.md").is_file() {
                out.push(instruction(base.join("AGENTS.md"), Tool::Claude, true));
            }
            if base.join("CLAUDE.md").is_file() {
                out.push(instruction(base.join("CLAUDE.md"), Tool::Claude, true));
            }
            for p in md_files(&base.join("rules"), true) {
                let start = read_text(&p).map(|t| !has_paths_header(&t)).unwrap_or(false);
                out.push(Pick { start, ..rule(p, false, vec![Tool::Claude]) });
            }
        }
    }
    if has(tools, Tool::Codex) {
        let names: Vec<String> = ["agents.override.md", "agents.md"].iter().map(|s| s.to_string()).chain(fallback.iter().cloned()).collect();
        for d in up_to_marker(root, home, &[".git".to_string()], false) {
            out.extend(named_in(d, &names).map(|p| instruction(p, Tool::Codex, false)));
        }
    }
    if has(tools, Tool::Gemini) {
        for d in up_to_marker(root, home, &gemini_markers(gemini, root), true) {
            for n in gnames {
                out.extend(named_in(d, std::slice::from_ref(n)).map(|p| instruction(p, Tool::Gemini, true)));
            }
        }
    }
    out
}

struct Pick {
    path: PathBuf,
    group: Group,
    user: bool,
    tools: Vec<Tool>,
    imports: bool,
    rule_file: bool,
    start: bool,
    instruction: bool,
}

fn rule(path: PathBuf, user: bool, tools: Vec<Tool>) -> Pick {
    Pick { path, group: Group::Rules, user, tools, imports: false, rule_file: false, start: false, instruction: false }
}

fn has_paths_header(text: &str) -> bool {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return false;
    }
    for l in lines {
        if l.trim() == "---" {
            return false;
        }
        if l.trim_start().starts_with("paths:") {
            return true;
        }
    }
    false
}

pub fn front_value(text: &str, key: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return None;
    }
    for l in lines {
        if l.trim() == "---" {
            return None;
        }
        if let Some(v) = l.trim_start().strip_prefix(&format!("{}:", key)) {
            return Some(v.trim().trim_matches(['"', '\'']).to_string());
        }
    }
    None
}

pub fn has_front(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next().map(str::trim) == Some("---") && lines.any(|l| l.trim() == "---")
}

pub fn build(root: PathBuf, homes: Homes, user: User, tools: Vec<Tool>) -> Scope {
    let Homes { home, claude, codex, gemini } = homes;
    let (fallback, codex_limit) = if has(&tools, Tool::Codex) { codex_config(&codex) } else { (Vec::new(), 32 * 1024) };
    let gnames = gemini_names(&gemini, &root);
    let agents = if has(&tools, Tool::Claude) { claude_agents_file(&root, &home, &claude) } else { AgentsFile::Never };
    let mut picks: Vec<Pick> = Vec::new();

    let mut rules = Vec::new();
    let mut tasks = Vec::new();
    let mut files = Vec::new();
    let walker = ignore::WalkBuilder::new(&root)
        .hidden(false)
        .require_git(false)
        .max_depth(Some(12))
        .filter_entry(|e| {
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                return true;
            }
            let n = e.file_name().to_string_lossy();
            let worktrees = n == "worktrees" && e.path().parent().map(|p| lower_name(p) == ".claude").unwrap_or(false);
            !(SKIP_DIRS.contains(&n.as_ref()) || worktrees)
        })
        .build();
    for e in walker.flatten() {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let p = e.path();
        if files.len() < MAX_INDEX {
            if let Ok(r) = p.strip_prefix(&root) {
                files.push(format!("/{}", r.to_string_lossy().replace('\\', "/").to_lowercase()));
            }
        }
        let n = lower_name(p);
        if TASK_NAMES.contains(&n.as_str()) {
            tasks.push(p.to_path_buf());
            continue;
        }
        let mut owners = Vec::new();
        let mut imports = false;
        if n == "claude.md" || n == "claude.local.md" {
            owners.push(Tool::Claude);
            imports = true;
        }
        if n == "agents.md" || n == "agents.override.md" || fallback.contains(&n) {
            owners.extend(pick(&tools, &[Tool::Codex, Tool::Antigravity]));
        }
        if n == "agents.md" && claude_reads_agents(agents, p, &home, &claude) {
            owners.push(Tool::Claude);
            imports = true;
        }
        if gnames.contains(&n) || n == "gemini.md" {
            owners.extend(pick(&tools, &[Tool::Gemini, Tool::Antigravity]));
            imports = true;
        }
        let known = ["claude.md", "claude.local.md", "agents.md", "agents.override.md", "gemini.md"].contains(&n.as_str()) || fallback.contains(&n) || gnames.contains(&n);
        if known {
            owners.sort();
            owners.dedup();
            let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
            let top = same(&dir, &root) || same(&dir, &root.join(".claude")) || same(&dir, &root.join(".agents"));
            rules.push(Pick { path: p.to_path_buf(), group: Group::Rules, user: false, start: top && !owners.is_empty(), tools: owners, imports, rule_file: false, instruction: true });
        }
    }
    picks.extend(rules);

    if has(&tools, Tool::Claude) {
        let base = root.join(".claude");
        for p in md_files(&base.join("rules"), true) {
            let start = read_text(&p).map(|t| !has_paths_header(&t)).unwrap_or(false);
            picks.push(Pick { start, ..rule(p, false, vec![Tool::Claude]) });
        }
        for p in md_files(&base.join("agents"), false).into_iter().chain(md_files(&base.join("commands"), true)).chain(skill_files(&base.join("skills"))) {
            picks.push(rule(p, false, vec![Tool::Claude]));
        }
        let local = root.join("CLAUDE.local.md");
        if local.is_file() {
            picks.push(Pick { imports: true, start: true, instruction: true, ..rule(local, false, vec![Tool::Claude]) });
        }
    }
    if has(&tools, Tool::Antigravity) {
        for d in [root.join(".agents").join("rules"), root.join(".agent").join("rules")] {
            for p in md_files(&d, false) {
                let start = read_text(&p).ok().and_then(|t| front_value(&t, "trigger")).map(|v| v == "always_on").unwrap_or(false);
                picks.push(Pick { rule_file: true, start, ..rule(p, false, vec![Tool::Antigravity]) });
            }
        }
    }
    let shared_skills = pick(&tools, &[Tool::Codex, Tool::Gemini, Tool::Antigravity]);
    if !shared_skills.is_empty() {
        for p in skill_files(&root.join(".agents").join("skills")) {
            picks.push(rule(p, false, shared_skills.clone()));
        }
    }
    if has(&tools, Tool::Gemini) {
        for p in skill_files(&root.join(".gemini").join("skills")) {
            picks.push(rule(p, false, vec![Tool::Gemini]));
        }
    }
    if has(&tools, Tool::Antigravity) {
        for p in skill_files(&root.join(".agent").join("skills")) {
            picks.push(rule(p, false, vec![Tool::Antigravity]));
        }
    }
    for p in tasks {
        picks.push(Pick { group: Group::Tasks, ..rule(p, false, Vec::new()) });
    }
    let memory_dir = if has(&tools, Tool::Claude) { find_memory(&claude, &root) } else { None };
    if let Some(m) = &memory_dir {
        for p in md_files(m, false) {
            let start = lower_name(&p) == "memory.md";
            picks.push(Pick { group: Group::Memory, start, ..rule(p, false, vec![Tool::Claude]) });
        }
    }

    let mut skill_roots: Vec<PathBuf> = Vec::new();
    if user != User::None {
        let all = user == User::All;
        if has(&tools, Tool::Claude) {
            for name in ["CLAUDE.md", "CLAUDE.local.md"] {
                let p = claude.join(name);
                if p.is_file() {
                    picks.push(Pick { imports: true, start: true, instruction: true, ..rule(p, true, vec![Tool::Claude]) });
                }
            }
            for p in md_files(&claude.join("rules"), true) {
                let start = read_text(&p).map(|t| !has_paths_header(&t)).unwrap_or(false);
                picks.push(Pick { start, ..rule(p, true, vec![Tool::Claude]) });
            }
            if all {
                for p in md_files(&claude.join("agents"), false).into_iter().chain(md_files(&claude.join("commands"), true)).chain(skill_files(&claude.join("skills"))) {
                    picks.push(rule(p, true, vec![Tool::Claude]));
                }
                skill_roots.push(claude.join("skills"));
            }
        }
        if has(&tools, Tool::Codex) {
            let over = codex.join("AGENTS.override.md");
            let p = if over.is_file() { over } else { codex.join("AGENTS.md") };
            if p.is_file() {
                picks.push(Pick { start: true, instruction: true, ..rule(p, true, vec![Tool::Codex]) });
            }
        }
        let gem = pick(&tools, &[Tool::Gemini, Tool::Antigravity]);
        if !gem.is_empty() {
            let present: Vec<PathBuf> = fs::read_dir(&gemini).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()).unwrap_or_default();
            for name in &gnames {
                if let Some(p) = present.iter().find(|x| lower_name(x) == *name) {
                    let owners = if name == "gemini.md" { gem.clone() } else { pick(&tools, &[Tool::Gemini]) };
                    picks.push(Pick { imports: true, start: true, instruction: true, ..rule(p.clone(), true, owners) });
                }
            }
        }
        if has(&tools, Tool::Antigravity) {
            for p in [gemini.join("AGENTS.md"), gemini.join("GEMINI.md"), gemini.join("config").join("AGENTS.md"), gemini.join("config").join("GEMINI.md")] {
                if p.is_file() {
                    picks.push(Pick { imports: lower_name(&p) == "gemini.md", start: true, instruction: true, ..rule(p, true, vec![Tool::Antigravity]) });
                }
            }
            for p in md_files(&gemini.join("config").join("rules"), false) {
                let start = read_text(&p).ok().and_then(|t| front_value(&t, "trigger")).map(|v| v == "always_on").unwrap_or(false);
                picks.push(Pick { rule_file: true, start, ..rule(p, true, vec![Tool::Antigravity]) });
            }
        }
        if all {
            let mut extra: Vec<(PathBuf, Vec<Tool>)> = Vec::new();
            if !pick(&tools, &[Tool::Codex, Tool::Gemini]).is_empty() {
                extra.push((home.join(".agents").join("skills"), pick(&tools, &[Tool::Codex, Tool::Gemini])));
            }
            if has(&tools, Tool::Gemini) {
                extra.push((gemini.join("skills"), vec![Tool::Gemini]));
            }
            if has(&tools, Tool::Antigravity) {
                extra.push((gemini.join("config").join("skills"), vec![Tool::Antigravity]));
                extra.push((gemini.join("antigravity-cli").join("skills"), vec![Tool::Antigravity]));
            }
            for (dir, owners) in extra {
                for p in skill_files(&dir) {
                    picks.push(rule(p, true, owners.clone()));
                }
                skill_roots.push(dir);
            }
        }
    }

    let from_parents = parent_picks(&root, &home, &claude, &gemini, &tools, &fallback, &gnames, agents);
    let parents: Vec<PathBuf> = from_parents.iter().map(|p| p.path.clone()).collect();
    picks.extend(from_parents);
    if has(&tools, Tool::Claude) {
        let excludes = claude_excludes(&claude, &root);
        picks.retain_mut(|p| {
            let loaded_as_rule = p.instruction || p.path.components().any(|c| c.as_os_str() == "rules");
            if loaded_as_rule && p.tools.contains(&Tool::Claude) && excludes.is_match(p.path.to_string_lossy().replace('\\', "/")) {
                p.tools.retain(|t| *t != Tool::Claude);
                return !p.tools.is_empty();
            }
            true
        });
    }

    let mut docs: Vec<Doc> = Vec::new();
    let mut unreadable = Vec::new();
    let mut taken: HashMap<String, usize> = HashMap::new();
    for pk in picks {
        let key = real(&pk.path);
        if let Some(d) = taken.get(&key).map(|i| &mut docs[*i]) {
            for t in pk.tools {
                if !d.tools.contains(&t) {
                    d.tools.push(t);
                }
            }
            d.tools.sort();
            d.imports |= pk.imports;
            d.start |= pk.start;
            d.rule_file |= pk.rule_file;
            d.instruction |= pk.instruction;
            continue;
        }
        match read_text(&pk.path) {
            Ok(text) => {
                taken.insert(key, docs.len());
                docs.push(Doc {
                    path: pk.path,
                    group: pk.group,
                    user: pk.user,
                    text,
                    tools: pk.tools,
                    imports: pk.imports,
                    rule_file: pk.rule_file,
                    start: pk.start,
                    instruction: pk.instruction,
                });
            }
            Err(e) => unreadable.push((pk.path, e)),
        }
    }

    let mut settings: Vec<Settings> = Vec::new();
    let mut add = |path: PathBuf, user: bool, tool: Tool, toml: bool, walk: Walk| {
        if path.is_file() && !settings.iter().any(|s| s.tool == tool && real(&s.path) == real(&path)) {
            settings.push(Settings { path, user, tool, toml, walk });
        }
    };
    if has(&tools, Tool::Claude) {
        for name in ["settings.json", "settings.local.json"] {
            add(root.join(".claude").join(name), false, Tool::Claude, false, Walk::HooksAndStatus);
        }
    }
    if has(&tools, Tool::Codex) {
        add(root.join(".codex").join("hooks.json"), false, Tool::Codex, false, Walk::Hooks);
        add(root.join(".codex").join("config.toml"), false, Tool::Codex, true, Walk::Hooks);
    }
    if has(&tools, Tool::Gemini) {
        add(root.join(".gemini").join("settings.json"), false, Tool::Gemini, false, Walk::Hooks);
    }
    if has(&tools, Tool::Antigravity) {
        add(root.join(".agents").join("hooks.json"), false, Tool::Antigravity, false, Walk::Whole);
    }
    if user != User::None {
        if has(&tools, Tool::Claude) {
            for name in ["settings.json", "settings.local.json"] {
                add(claude.join(name), true, Tool::Claude, false, Walk::HooksAndStatus);
            }
        }
        if has(&tools, Tool::Codex) {
            add(codex.join("hooks.json"), true, Tool::Codex, false, Walk::Hooks);
            add(codex.join("config.toml"), true, Tool::Codex, true, Walk::Hooks);
        }
        if has(&tools, Tool::Gemini) {
            add(gemini.join("settings.json"), true, Tool::Gemini, false, Walk::Hooks);
        }
        if has(&tools, Tool::Antigravity) {
            add(gemini.join("config").join("hooks.json"), true, Tool::Antigravity, false, Walk::Whole);
            add(gemini.join("antigravity-cli").join("settings.json"), true, Tool::Antigravity, false, Walk::Nothing);
        }
    }

    let (gitignore, _) = ignore::gitignore::Gitignore::new(root.join(".gitignore"));
    let mut skill_index = Vec::new();
    for dir in skill_roots {
        file_index(&dir, &dir, 6, &mut skill_index);
    }
    Scope { root, home, claude, codex, gemini, tools, docs, settings, memory_dir, unreadable, gitignore, files, skill_files: skill_index, codex_limit, parents }
}
