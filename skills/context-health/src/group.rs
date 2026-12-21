use crate::checks::Day;
use crate::scope::{self, User};
use crate::{check, homes_of, Args, Report};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const DEPTH: usize = 4;
const SKIP: [&str; 6] = ["node_modules", "__pycache__", "target", "dist", "build", "venv"];
const MARKS: [&str; 9] = ["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "GEMINI.md", ".claude", ".agents", ".agent", ".codex", ".gemini"];

#[derive(Serialize)]
struct Row {
    folder: String,
    score: i64,
    findings: usize,
    old_records: usize,
    files_to_read: usize,
    unreadable: usize,
}

#[derive(Serialize)]
struct Table {
    group: String,
    today: String,
    projects: Vec<Row>,
}

fn projects(dir: &Path, depth: usize, inside: bool, out: &mut Vec<PathBuf>) {
    let found = dir.join(".git").exists() || !inside && MARKS.iter().any(|m| dir.join(m).exists());
    if found {
        out.push(dir.to_path_buf());
    }
    if depth == 0 {
        return;
    }
    let mut below: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            !n.starts_with('.') && !SKIP.contains(&n.as_str())
        })
        .map(|e| e.path())
        .collect();
    below.sort();
    for d in below {
        projects(&d, depth - 1, inside || found && depth < DEPTH, out);
    }
}

fn one(a: &Args, root: &Path, home: &Path, claude: &Path, today: Day, user: User) -> Report {
    let homes = homes_of(a, home, claude);
    let tools = a.tools.clone().unwrap_or_else(|| scope::detect(root, &homes));
    check(root, &scope::build(root.to_path_buf(), homes, user, tools), today)
}

pub fn run(a: &Args, group: &Path, home: &Path, claude: &Path, today: Day, user: User) -> ExitCode {
    let mut list = Vec::new();
    projects(group, DEPTH, false, &mut list);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(4);
    let mut rows = Vec::new();
    for part in list.chunks(workers) {
        let done: Vec<Report> = std::thread::scope(|s| {
            let running: Vec<_> = part.iter().map(|p| s.spawn(move || one(a, p, home, claude, today, user))).collect();
            running.into_iter().map(|h| h.join().expect("check")).collect()
        });
        for (p, r) in part.iter().zip(done) {
            let folder = p.strip_prefix(group).map(|x| x.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            rows.push(Row {
                folder: if folder.is_empty() { ".".into() } else { folder },
                score: r.score,
                findings: r.findings.len(),
                old_records: r.old_records.len(),
                files_to_read: r.scanned.files_to_read,
                unreadable: r.unreadable.len(),
            });
        }
    }
    let table = Table { group: group.to_string_lossy().to_string(), today: format!("{:04}-{:02}-{:02}", today.0, today.1, today.2), projects: rows };
    if a.json {
        println!("{}", serde_json::to_string_pretty(&table).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    println!("context-health {}  {}", env!("CARGO_PKG_VERSION"), table.group);
    println!("Projects: {} (folders with .git or agent files, down to {} levels). Date {}.", table.projects.len(), DEPTH, table.today);
    if user == User::None {
        println!("Global files are the same for every project and are not in this table; add --user to include them.");
    }
    println!();
    println!("{:>5}  {:>8}  {:>11}  {:>13}  folder", "score", "findings", "old records", "files to read");
    for r in &table.projects {
        let note = if r.unreadable > 0 { format!("  ({} files could not be read)", r.unreadable) } else { String::new() };
        println!("{:>5}  {:>8}  {:>11}  {:>13}  {}{}", r.score, r.findings, r.old_records, r.files_to_read, r.folder, note);
    }
    println!();
    println!("For the findings of one project, run the check on that folder. Rules that contradict each other between projects are not checked.");
    ExitCode::SUCCESS
}
