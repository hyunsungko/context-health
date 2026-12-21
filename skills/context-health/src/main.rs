mod checks;
mod context;
mod group;
mod report;
mod scan;
mod scope;
mod sessions;

use checks::{Day, Finding};
use scope::{Group, Tool, User};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const RULES: [(&str, &str, f64, f64); 10] = [
    ("settings", "settings file unreadable or not valid JSON/TOML", 5.0, 15.0),
    ("hook", "hook or status line runs a missing file", 3.0, 15.0),
    ("format", "Antigravity rule file the tool will skip", 1.0, 5.0),
    ("size", "instruction file or MEMORY.md larger than the tool reads", 1.0, 5.0),
    ("import", "@import points to a missing file", 3.0, 15.0),
    ("link", "markdown link points to a missing file", 1.0, 10.0),
    ("path", "path named in the text does not exist", 1.0, 10.0),
    ("duplicate", "duplicate file or repeated long lines", 1.0, 10.0),
    ("drift", "copies of the same instructions for different tools differ", 1.0, 10.0),
    ("overdue", "open task past its due date", 0.5, 5.0),
];

const NOT_CHECKED: [&str; 7] = [
    "whether hooks run correctly (only that their files exist)",
    "contradictions in meaning between rules",
    "plugins, extensions, MCP servers and enterprise policy files",
    "Codex memories, Gemini private memory and Antigravity knowledge items (state the tools generate)",
    "Antigravity App and IDE conversations (only the CLI's are read)",
    "whether a path that is only named (not linked) is meant to exist yet",
    "whether the agent really read the files it lists as read",
];

const HELP: &str = "context-health: check the files that Claude Code, Codex, Gemini CLI and Antigravity read for broken references, duplicates and overdue tasks.

Usage:
  context-health [PROJECT_DIR] [options]            check and print the findings
  context-health prepare [PROJECT_DIR] [options]    print the findings, the files to read and a digest of recent sessions
  context-health report [PROJECT_DIR] [options]     write one HTML report
  context-health --group FOLDER [options]           check every project below FOLDER and print one table

Options:
  --tool LIST         tools to check, comma separated: claude, codex, gemini, antigravity, or auto (default:
                      auto, every tool whose folder is on this PC or whose files are in the project)
  --user              also check your user-level files (global instruction files, rules, settings and hooks;
                      also agents, commands and skills). prepare and report always include the global
                      instruction files, rules, settings and hooks; --user adds agents, commands and skills
  --group FOLDER      check every project below FOLDER, one by one, and print one table (also with --json)
  --context FILE      report: file with the text that Claude Code's /context prints
  --analysis FILE     report: JSON file with the agent's analysis
  --out FILE          report: where to write the HTML (default: HOME/.context-health/<project>-<date>.html)
  --lang en|ko        report: language of the page labels (default: en)
  --sessions N        prepare and report: how many recent sessions to read (default: 10)
  --all               also list paths that could not be judged (not counted in the score)
  --json              print JSON instead of text
  --today YYYY-MM-DD  date used for overdue tasks (default: today, local time)
  --home DIR          home folder (default: USERPROFILE or HOME)
  --claude-dir DIR    Claude config folder (default: CLAUDE_CONFIG_DIR or HOME/.claude)
  --codex-home DIR    Codex folder (default: CODEX_HOME or HOME/.codex)
  -V, --version       print version
  -h, --help          print this help

Ignore a finding: add its key (shown under each finding) as one line in PROJECT_DIR/.context-health-ignore.
The check only reads files. report writes one HTML file and nothing else.";

#[derive(Serialize)]
struct Deduction {
    kind: &'static str,
    label: &'static str,
    count: usize,
    per: f64,
    cap: f64,
    points: f64,
}

#[derive(Serialize)]
struct Scanned {
    rules: usize,
    memory: usize,
    tasks: usize,
    settings: usize,
    hook_commands: usize,
    memory_dir: Option<String>,
    files_to_read: usize,
    files: Vec<String>,
}

#[derive(Serialize)]
struct Report {
    tool: &'static str,
    version: &'static str,
    tools: Vec<String>,
    root: String,
    today: String,
    score: i64,
    deductions: Vec<Deduction>,
    findings: Vec<Finding>,
    unclear: Vec<Finding>,
    old_records: Vec<Finding>,
    ignored: usize,
    unreadable: Vec<String>,
    scanned: Scanned,
    not_checked: Vec<&'static str>,
}

#[derive(PartialEq)]
enum Cmd {
    Check,
    Prepare,
    Report,
}

struct Args {
    cmd: Cmd,
    analysis: Option<PathBuf>,
    context: Option<PathBuf>,
    group: Option<PathBuf>,
    out: Option<PathBuf>,
    lang: String,
    sessions: usize,
    root: PathBuf,
    user: bool,
    all: bool,
    json: bool,
    today: Option<Day>,
    home: Option<PathBuf>,
    claude: Option<PathBuf>,
    codex: Option<PathBuf>,
    tools: Option<Vec<Tool>>,
}

fn parse_day(s: &str) -> Option<Day> {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 {
        return None;
    }
    let d = (p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?);
    ((1..=12).contains(&d.1) && (1..=31).contains(&d.2)).then_some(d)
}

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
}

fn today_local() -> Day {
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    (t.year as i32, t.month as u32, t.day as u32)
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut a = Args { cmd: Cmd::Check, analysis: None, context: None, group: None, out: None, lang: "en".into(), sessions: 10, root: PathBuf::from("."), user: false, all: false, json: false, today: None, home: None, claude: None, codex: None, tools: None };
    let mut it = std::env::args().skip(1);
    let mut root_set = false;
    let mut first = true;
    while let Some(x) = it.next() {
        if std::mem::take(&mut first) && (x == "prepare" || x == "report") {
            a.cmd = if x == "prepare" { Cmd::Prepare } else { Cmd::Report };
            continue;
        }
        let mut value = |name: &str| it.next().ok_or(format!("{} needs a value", name));
        match x.as_str() {
            "-h" | "--help" => {
                println!("{}", HELP);
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("context-health {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--user" => a.user = true,
            "--all" => a.all = true,
            "--json" => a.json = true,
            "--today" => {
                let v = value("--today")?;
                a.today = Some(parse_day(&v).ok_or("--today must be YYYY-MM-DD")?);
            }
            "--home" => a.home = Some(PathBuf::from(value("--home")?)),
            "--claude-dir" => a.claude = Some(PathBuf::from(value("--claude-dir")?)),
            "--codex-home" => a.codex = Some(PathBuf::from(value("--codex-home")?)),
            "--tool" | "--tools" => {
                let v = value("--tool")?;
                if v.trim() != "auto" {
                    let mut list = Vec::new();
                    for part in v.split(',').filter(|p| !p.trim().is_empty()) {
                        let t = Tool::parse(part).ok_or(format!("unknown tool {} (use claude, codex, gemini, antigravity or auto)", part.trim()))?;
                        if !list.contains(&t) {
                            list.push(t);
                        }
                    }
                    list.sort();
                    a.tools = Some(list);
                }
            }
            "--analysis" => a.analysis = Some(PathBuf::from(value("--analysis")?)),
            "--context" => a.context = Some(PathBuf::from(value("--context")?)),
            "--group" => a.group = Some(PathBuf::from(value("--group")?)),
            "--out" => a.out = Some(PathBuf::from(value("--out")?)),
            "--lang" => {
                let v = value("--lang")?;
                if v != "en" && v != "ko" {
                    return Err("--lang must be en or ko".into());
                }
                a.lang = v;
            }
            "--sessions" => a.sessions = value("--sessions")?.parse().map_err(|_| "--sessions must be a number")?,
            s if s.starts_with('-') => return Err(format!("unknown option {}", s)),
            s if !root_set => {
                a.root = PathBuf::from(s);
                root_set = true;
            }
            s => return Err(format!("unexpected argument {}", s)),
        }
    }
    if a.group.is_some() && (a.cmd != Cmd::Check || root_set) {
        return Err("--group checks a folder of projects; use it without prepare, report or a project folder".into());
    }
    Ok(Some(a))
}

fn absolute(p: &Path) -> PathBuf {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = p.to_string_lossy().to_string();
    let s = s.trim_end_matches(['\\', '/']);
    if s.is_empty() || s.ends_with(':') {
        p
    } else {
        PathBuf::from(s)
    }
}

fn load_ignore(root: &Path) -> HashSet<String> {
    scope::read_text(&root.join(".context-health-ignore"))
        .map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect())
        .unwrap_or_default()
}

fn score(findings: &[Finding]) -> (i64, Vec<Deduction>) {
    let mut ded = Vec::new();
    let mut total = 0.0;
    for (kind, label, per, cap) in RULES {
        let count = findings.iter().filter(|f| f.kind == kind).count();
        let points = (count as f64 * per).min(cap);
        total += points;
        ded.push(Deduction { kind, label, count, per, cap, points });
    }
    (((100.0 - total).max(0.0) + 1e-9).floor() as i64, ded)
}

fn print_text(r: &Report, all: bool) {
    println!("context-health {}  {}", r.version, r.root);
    println!("Tools: {}", if r.tools.is_empty() { "none found".to_string() } else { r.tools.join(", ") });
    let s = &r.scanned;
    println!(
        "Checked {} rule files, {} memory files, {} task files, {} settings files ({} hook commands). Date {}.",
        s.rules, s.memory, s.tasks, s.settings, s.hook_commands, r.today
    );
    match &s.memory_dir {
        Some(m) => println!("Memory folder: {}", m),
        None => println!("Memory folder: none found for this project"),
    }
    println!();
    println!("Score: {}/100  (100 minus the points below; it counts findings, it does not judge them)", r.score);
    for d in r.deductions.iter().filter(|d| d.count > 0) {
        println!("  -{:<5} {} x {}  {} (cap {})", d.points, d.count, d.per, d.label, d.cap);
    }
    println!();
    if r.findings.is_empty() {
        println!("No findings.");
    } else {
        println!("Findings ({}):", r.findings.len());
        for f in &r.findings {
            let at = if f.line > 0 { format!("{}:{}", f.file, f.line) } else { f.file.clone() };
            let tool = if r.tools.len() > 1 && !f.tool.is_empty() { format!(" ({})", f.tool) } else { String::new() };
            println!("  [{}]{} {}  {}", f.kind, tool, at, f.message);
            println!("      ignore key: {}", f.key());
        }
    }
    if !r.old_records.is_empty() {
        println!();
        println!("Old records ({}), not counted. The line says the file was removed or moved, or is a finished task, and the path does not exist:", r.old_records.len());
        for f in &r.old_records {
            println!("  [{}] {}:{}  {}", f.kind, f.file, f.line, f.target);
        }
    }
    if !r.unclear.is_empty() {
        println!();
        if all {
            println!("Could not judge ({}), not counted. These may be paths that will be made later, or paths relative to a folder the tool cannot guess:", r.unclear.len());
            for f in &r.unclear {
                println!("  [{}] {}:{}  {}", f.kind, f.file, f.line, f.target);
            }
        } else {
            println!("{} more paths could not be judged and are not counted. Run with --all to list them.", r.unclear.len());
        }
    }
    if r.ignored > 0 {
        println!("{} findings hidden by .context-health-ignore.", r.ignored);
    }
    for u in &r.unreadable {
        println!("Could not read: {}", u);
    }
    println!();
    println!("Not checked: {}.", r.not_checked.join("; "));
}

fn check(root: &Path, sc: &scope::Scope, today: Day) -> Report {
    let mut all: Vec<Finding> = Vec::new();
    let (hook_findings, hook_commands) = checks::hooks(sc);
    all.extend(hook_findings);
    all.extend(checks::references(sc));
    all.extend(checks::duplicates(sc));
    all.extend(checks::overdue(sc, today));
    all.extend(checks::formats(sc));

    let skip = load_ignore(root);
    let before = all.len();
    all.retain(|f| !skip.contains(&f.key()));
    let ignored = before - all.len();
    let order = |k: &str| RULES.iter().position(|r| r.0 == k).unwrap_or(99);
    all.sort_by(|x, y| (order(x.kind), &x.file, x.line).cmp(&(order(y.kind), &y.file, y.line)));
    let (old_records, now): (Vec<Finding>, Vec<Finding>) = all.into_iter().partition(|f| f.old);
    let (findings, unclear): (Vec<Finding>, Vec<Finding>) = now.into_iter().partition(|f| f.counted);
    let (value, deductions) = score(&findings);

    let count = |g: Group| sc.docs.iter().filter(|d| d.group == g).count();
    Report {
        tool: "context-health",
        version: env!("CARGO_PKG_VERSION"),
        tools: sc.tools.iter().map(|t| t.label().to_string()).collect(),
        root: root.to_string_lossy().to_string(),
        today: format!("{:04}-{:02}-{:02}", today.0, today.1, today.2),
        score: value,
        deductions,
        findings,
        unclear,
        old_records,
        ignored,
        unreadable: sc.unreadable.iter().map(|(p, e)| format!("{}: {}", checks::display(sc, p), e)).collect(),
        scanned: Scanned {
            rules: count(Group::Rules),
            memory: count(Group::Memory),
            tasks: count(Group::Tasks),
            settings: sc.settings.len(),
            hook_commands,
            memory_dir: sc.memory_dir.as_ref().map(|m| checks::display(sc, m)),
            files_to_read: report::reading_list(sc).len(),
            files: sc.docs.iter().map(|d| format!("{}: {}", d.group.name(), checks::display(sc, &d.path))).collect(),
        },
        not_checked: NOT_CHECKED.to_vec(),
    }
}

fn prepare(r: &Report, sc: &scope::Scope, limit: usize) {
    print_text(r, true);
    println!();
    println!("== Files to read ({}) ==", report::reading_list(sc).len());
    println!("Read these files to find rules that contradict each other, repeat each other, or are no longer needed.");
    println!("\"start\" marks files the tool reads at the start of every session. The tool names are in brackets.");
    let start = report::start_files(sc);
    for f in &start {
        println!("  start   [{}] {}  ({} lines)", f.tool, f.path, f.lines);
    }
    for d in &sc.docs {
        let shown = checks::display(sc, &d.path);
        if start.iter().any(|s| scope::real(&s.full) == scope::real(&d.path)) {
            continue;
        }
        println!("  {:<7} [{}] {}  ({} lines)", d.group.name(), scope::labels(&d.tools), shown, d.text.lines().count());
    }
    let hooks = checks::hook_list(sc);
    if !hooks.is_empty() {
        println!();
        println!("== Hooks ==");
        for (tool, file, event, cmd) in &hooks {
            println!("  [{}] {} {}: {}", tool.label(), file, event, cmd);
        }
    }
    println!();
    let list = sessions::recent(sc, limit);
    println!("== Recent sessions ({}) ==", list.len());
    print!("{}", sessions::digest(&list));
}

struct Written {
    path: PathBuf,
    rules: usize,
    read: usize,
    total: usize,
}

fn write_report(a: &Args, r: &Report, sc: &scope::Scope) -> Result<Written, String> {
    let analysis: report::Analysis = match &a.analysis {
        Some(p) => {
            let text = scope::read_text(p).map_err(|e| format!("cannot read {}: {}", p.display(), e))?;
            serde_json::from_str(&text).map_err(|e| format!("{} is not valid analysis JSON: {}", p.display(), e))?
        }
        None => report::Analysis::default(),
    };
    let loaded = a.context.as_ref().and_then(|p| match context::read(p, sc) {
        Ok(x) => Some(x),
        Err(e) => {
            println!("The --context file {} was not used: {}.", p.display(), e);
            None
        }
    });
    let list = sessions::recent(sc, a.sessions);
    let reading = report::reading(sc, &analysis);
    let (read, total) = (reading.read, reading.total);
    let project = sc.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
    let page = report::Page {
        lang: &a.lang,
        version: r.version,
        project: project.clone(),
        today: r.today.clone(),
        score: r.score,
        categories: report::categories(&r.findings),
        findings: &r.findings,
        unclear: r.unclear.len(),
        old: &r.old_records,
        reading,
        loaded,
        ignored: r.ignored,
        rule_files: r.scanned.rules,
        memory_files: r.scanned.memory,
        start: report::start_files(sc),
        stats: sessions::stats(&list),
        analysis: &analysis,
        analyzed: a.analysis.is_some(),
        tools: r.tools.clone(),
        not_checked: NOT_CHECKED.iter().skip(1).copied().collect(),
    };
    let clean = report::Clean::new(&sc.root, &sc.home);
    let html = report::html(&page, &clean);
    let safe: String = project.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let out = a.out.clone().unwrap_or_else(|| sc.home.join(".context-health").join(format!("{}-{}.html", safe, r.today)));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot make {}: {}", parent.display(), e))?;
    }
    std::fs::write(&out, html).map_err(|e| format!("cannot write {}: {}", out.display(), e))?;
    Ok(Written { path: absolute(&out), rules: analysis.rules.len(), read, total })
}

fn homes_of(a: &Args, home: &Path, claude: &Path) -> scope::Homes {
    let codex = absolute(&a.codex.clone().or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from)).unwrap_or_else(|| home.join(".codex")));
    scope::Homes { gemini: home.join(".gemini"), home: home.to_path_buf(), claude: claude.to_path_buf(), codex }
}

fn main() -> ExitCode {
    let a = match parse_args() {
        Ok(Some(a)) => a,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("context-health: {}\nRun context-health --help for usage.", e);
            return ExitCode::from(2);
        }
    };
    let root = absolute(a.group.as_ref().unwrap_or(&a.root));
    if !root.is_dir() {
        eprintln!("context-health: not a folder: {}", root.display());
        return ExitCode::from(2);
    }
    let home = a
        .home
        .clone()
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let home = absolute(&home);
    let claude = a.claude.clone().or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)).unwrap_or_else(|| home.join(".claude"));
    let claude = absolute(&claude);
    let today = a.today.unwrap_or_else(today_local);
    let user = match (&a.cmd, a.user) {
        (Cmd::Check, false) => User::None,
        (_, true) => User::All,
        (_, false) => User::Core,
    };
    if a.group.is_some() {
        return group::run(&a, &root, &home, &claude, today, user);
    }
    let homes = homes_of(&a, &home, &claude);
    let tools = a.tools.clone().unwrap_or_else(|| scope::detect(&root, &homes));
    let sc = scope::build(root.clone(), homes, user, tools);
    let report = check(&root, &sc, today);
    if a.cmd == Cmd::Prepare {
        prepare(&report, &sc, a.sessions);
        return ExitCode::SUCCESS;
    }
    if a.cmd == Cmd::Report {
        return match write_report(&a, &report, &sc) {
            Ok(w) => {
                println!("Report written: {}", w.path.display());
                println!("Read {} of {} files.", w.read, w.total);
                println!("Counted score: {}/100. Findings: {}.", report.score, report.findings.len());
                println!("Rule problems found by reading, not in the score: {}.", w.rules);
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("context-health: {}", e);
                ExitCode::from(2)
            }
        };
    }
    if a.json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    } else {
        print_text(&report, a.all);
    }
    ExitCode::SUCCESS
}
