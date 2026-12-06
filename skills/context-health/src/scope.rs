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

pub struct Doc {
    pub path: PathBuf,
    pub group: Group,
    pub user: bool,
    pub text: String,
}

pub struct Scope {
    pub root: PathBuf,
    pub home: PathBuf,
    pub claude: PathBuf,
    pub docs: Vec<Doc>,
    pub settings: Vec<(PathBuf, bool)>,
    pub memory_dir: Option<PathBuf>,
    pub unreadable: Vec<(PathBuf, String)>,
    pub gitignore: ignore::gitignore::Gitignore,
    pub files: Vec<String>,
    pub skill_files: Vec<String>,
}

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

const RULE_NAMES: [&str; 3] = ["claude.md", "claude.local.md", "agents.md"];
const TASK_NAMES: [&str; 4] = ["todo.md", "tasks.md", "status.md", "roadmap.md"];
const SKIP_DIRS: [&str; 4] = [".git", "node_modules", ".venv", "__pycache__"];
const MAX_INDEX: usize = 200_000;

pub fn encode_project(root: &Path) -> String {
    root.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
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

fn claude_tree(base: &Path, all: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for name in ["CLAUDE.md", "CLAUDE.local.md"] {
        let p = base.join(name);
        if p.is_file() {
            out.push(p);
        }
    }
    out.extend(md_files(&base.join("rules"), true));
    if !all {
        return out;
    }
    out.extend(md_files(&base.join("agents"), false));
    out.extend(md_files(&base.join("commands"), true));
    out.extend(skill_files(&base.join("skills")));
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

fn walk_project(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<String>) {
    let mut rules = Vec::new();
    let mut tasks = Vec::new();
    let mut files = Vec::new();
    let walker = ignore::WalkBuilder::new(root)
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
            if let Ok(r) = p.strip_prefix(root) {
                files.push(format!("/{}", r.to_string_lossy().replace('\\', "/").to_lowercase()));
            }
        }
        let n = lower_name(p);
        if RULE_NAMES.contains(&n.as_str()) {
            rules.push(p.to_path_buf());
        } else if TASK_NAMES.contains(&n.as_str()) {
            tasks.push(p.to_path_buf());
        }
    }
    (rules, tasks, files)
}

pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).replace("\r\n", "\n"))
}

pub fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase().replace('\\', "/") == b.to_string_lossy().to_lowercase().replace('\\', "/")
}

pub fn build(root: PathBuf, home: PathBuf, claude: PathBuf, user: User) -> Scope {
    let mut picks: Vec<(PathBuf, Group, bool)> = Vec::new();
    let (rules, tasks, files) = walk_project(&root);
    for p in rules {
        picks.push((p, Group::Rules, false));
    }
    for p in claude_tree(&root.join(".claude"), true) {
        picks.push((p, Group::Rules, false));
    }
    let local = root.join("CLAUDE.local.md");
    if local.is_file() {
        picks.push((local, Group::Rules, false));
    }
    for p in tasks {
        picks.push((p, Group::Tasks, false));
    }
    let memory_dir = find_memory(&claude, &root);
    if let Some(m) = &memory_dir {
        for p in md_files(m, false) {
            picks.push((p, Group::Memory, false));
        }
    }
    if user != User::None {
        for p in claude_tree(&claude, user == User::All) {
            picks.push((p, Group::Rules, true));
        }
    }
    let mut docs: Vec<Doc> = Vec::new();
    let mut unreadable = Vec::new();
    for (path, group, is_user) in picks {
        if docs.iter().any(|d| same(&d.path, &path)) {
            continue;
        }
        match read_text(&path) {
            Ok(text) => docs.push(Doc { path, group, user: is_user, text }),
            Err(e) => unreadable.push((path, e)),
        }
    }
    let mut settings = Vec::new();
    for name in ["settings.json", "settings.local.json"] {
        let p = root.join(".claude").join(name);
        if p.is_file() {
            settings.push((p, false));
        }
    }
    if user != User::None {
        for name in ["settings.json", "settings.local.json"] {
            let p = claude.join(name);
            if p.is_file() {
                settings.push((p, true));
            }
        }
    }
    let (gitignore, _) = ignore::gitignore::Gitignore::new(root.join(".gitignore"));
    let mut skill_files = Vec::new();
    if user == User::All {
        let skills = claude.join("skills");
        file_index(&skills, &skills, 6, &mut skill_files);
    }
    Scope { root, home, claude, docs, settings, memory_dir, unreadable, gitignore, files, skill_files }
}
