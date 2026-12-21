use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    claude: PathBuf,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("proj");
    let home = tmp.path().join("home");
    let claude = home.join(".claude");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&claude).unwrap();
    let real = std::env::var("USERPROFILE").unwrap_or_default().replace('\\', "/");
    fs::write(claude.join("settings.local.json"), serde_json::json!({"claudeMdExcludes": [format!("{real}/.claude/**")]}).to_string()).unwrap();
    Fx { _tmp: tmp, root, home, claude }
}

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn run(f: &Fx, extra: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_context-health"))
        .env_remove("CODEX_HOME")
        .arg(&f.root)
        .args(["--json", "--today", "2026-06-15", "--home"])
        .arg(&f.home)
        .arg("--claude-dir")
        .arg(&f.claude)
        .args(extra)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

fn targets(v: &Value, list: &str, kind: &str) -> Vec<String> {
    v[list]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == kind)
        .map(|f| f["target"].as_str().unwrap().to_string())
        .collect()
}

fn has(v: &Value, list: &str, kind: &str, target: &str) -> bool {
    targets(v, list, kind).iter().any(|t| t == target)
}

#[test]
fn markdown_links() {
    let f = fx();
    put(&f.root.join("docs/real.md"), "x");
    put(
        &f.root.join("CLAUDE.md"),
        "[ok](docs/real.md) [gone](docs/gone.md) [web](https://example.com/a.md) [anchor](#top) [frag](docs/real.md#part)\n\
         [space](docs/my%20file.md) [mail](mailto:a@b.c) [site](/nowhere/page)\n\
         `[in code](docs/code.md)`\n```\n[fenced](docs/fenced.md)\n```\n",
    );
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "link"), vec!["docs/gone.md", "docs/my file.md"]);
    assert!(has(&v, "unclear", "link", "/nowhere/page"));
}

#[test]
fn imports_only_in_claude_md() {
    let f = fx();
    put(&f.root.join("docs/a.md"), "x");
    put(
        &f.root.join("CLAUDE.md"),
        "See @docs/a.md and @docs/missing.md and @~/.claude/nothere.md.\nEmail me@site.com, package @scope/pkg, decorator @property, `@docs/span.md`\n",
    );
    put(&f.root.join("sub/AGENTS.md"), "@docs/missing.md is not an import here\n");
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "import"), vec!["@docs/missing.md", "@~/.claude/nothere.md"]);
}

#[test]
fn import_relative_to_its_own_file() {
    let f = fx();
    put(&f.root.join("pkg/notes.md"), "x");
    put(&f.root.join("pkg/CLAUDE.md"), "@notes.md\n@./notes.md\n");
    let v = run(&f, &[]);
    assert!(targets(&v, "findings", "import").is_empty());
}

#[test]
fn backtick_paths() {
    let f = fx();
    put(&f.root.join("src/main.rs"), "x");
    put(&f.root.join("src/deep/widgets/button.tsx"), "x");
    put(&f.root.join(".gitignore"), "out/\n");
    fs::create_dir_all(f.root.join("out")).unwrap();
    let abs_missing = f.root.join("nowhere").join("x.md");
    let text = format!(
        "Real `src/main.rs` and `src/main.rs:12`.\n\
         Missing `src/old.rs` under an existing folder.\n\
         Unknown folder `lib/thing.rs`.\n\
         Tail match `widgets/button.tsx`.\n\
         Ignored output `out/report.json`.\n\
         Absolute `{}`.\n\
         Placeholder `src/NNN-name.rs`, `src/<name>.rs` and `logs/YYYY-MM-DD.md` and `src/*.rs`.\n\
         Web `https://example.com/x.json` and mime `text/html`.\n\
         Command `python src/run.py --fast`.\n\
         The file `src/removed.rs` was removed last week.\n\
         Missing folder `src/gone/`.\n\
         ```\n`src/fenced.rs`\n```\n",
        abs_missing.display()
    );
    put(&f.root.join("CLAUDE.md"), &text);
    let v = run(&f, &[]);
    let counted = targets(&v, "findings", "path");
    assert_eq!(counted, vec!["src/old.rs".to_string(), abs_missing.display().to_string()]);
    let unclear = targets(&v, "unclear", "path");
    assert!(unclear.contains(&"lib/thing.rs".to_string()));
    assert!(unclear.contains(&"src/gone/".to_string()));
    for not in ["widgets/button.tsx", "out/report.json", "src/removed.rs", "src/fenced.rs", "text/html"] {
        assert!(!counted.contains(&not.to_string()) && !unclear.contains(&not.to_string()), "{}", not);
    }
}

#[test]
fn absolute_paths_count_only_under_an_existing_folder() {
    let f = fx();
    fs::create_dir_all(f.home.join(".config")).unwrap();
    put(&f.root.join("CLAUDE.md"), "Keys live in `~/.env`, `~/.config/tool/missing.json` and `~/.othertool/skills/x.json`.\n");
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "path"), vec!["~/.config/tool/missing.json"]);
    assert!(has(&v, "unclear", "path", "~/.env"));
    assert!(has(&v, "unclear", "path", "~/.othertool/skills/x.json"));
}

#[test]
fn sentence_on_previous_line_says_file_is_made_later() {
    let f = fx();
    put(&f.root.join("src/main.rs"), "x");
    put(&f.root.join("CLAUDE.md"), "When you log in, credentials are written\nto `src/creds.json`.\n\nMissing `src/old.rs`.\n");
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "path"), vec!["src/old.rs"]);
}

#[test]
fn user_skills_may_point_into_other_skills() {
    let f = fx();
    let skills = f.claude.join("skills");
    put(&skills.join("core/references/recipes.md"), "x");
    put(&skills.join("audio/references/own.md"), "x");
    fs::create_dir_all(f.home.join(".cache")).unwrap();
    put(
        &skills.join("audio/SKILL.md"),
        "---\nname: audio\ndescription: x\n---\nSee `references/recipes.md`, `references/gone.md`, `../core/references/gone.md` and `.cache/limit.json`.\n",
    );
    put(&f.root.join("CLAUDE.md"), "ok\n");
    let v = run(&f, &["--user"]);
    assert_eq!(targets(&v, "findings", "path"), vec!["references/gone.md", "../core/references/gone.md"]);
    assert!(has(&v, "unclear", "path", ".cache/limit.json"));
}

#[test]
fn hooks_and_settings() {
    let f = fx();
    put(&f.root.join(".claude/hooks/ok.py"), "print()");
    put(
        &f.root.join(".claude/settings.json"),
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[
            {"type":"command","command":"python \"$CLAUDE_PROJECT_DIR\"/.claude/hooks/ok.py"},
            {"type":"command","command":"python ${CLAUDE_PROJECT_DIR}/.claude/hooks/gone.py --flag"},
            {"type":"command","command":"echo hi"}]}]},
           "statusLine":{"type":"command","command":"bash .claude/status.sh"}}"#,
    );
    put(&f.root.join(".claude/settings.local.json"), "{ not json");
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "hook"), vec!["${CLAUDE_PROJECT_DIR}/.claude/hooks/gone.py", ".claude/status.sh"]);
    assert_eq!(targets(&v, "findings", "settings").len(), 1);
    assert_eq!(v["scanned"]["hook_commands"], 4);
}

#[test]
fn duplicates() {
    let f = fx();
    let long = "This sentence is long enough to count as a long line because it runs past one hundred characters easily, number";
    let body = "same file body that is long enough to be compared as a whole file. ".repeat(5);
    put(&f.root.join("CLAUDE.md"), &body);
    put(&f.root.join("AGENTS.md"), &body);
    put(&f.root.join(".claude/rules/a.md"), &body);
    put(&f.root.join(".claude/rules/b.md"), &format!("{long} 1\n{long} 2\n{long} 3\nunique b\n"));
    put(&f.root.join(".claude/rules/c.md"), &format!("{long} 1\n{long} 2\n{long} 3\nunique c\n"));
    put(&f.root.join(".claude/rules/d.md"), &format!("{long} 1\n{long} 2\nunique d\n"));
    let v = run(&f, &[]);
    let d: Vec<String> = v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "duplicate")
        .map(|f| format!("{} = {}", f["file"].as_str().unwrap(), f["target"].as_str().unwrap()))
        .collect();
    assert_eq!(d.len(), 2, "{:?}", d);
    assert!(d.iter().any(|t| ["CLAUDE.md", "AGENTS.md", ".claude/rules/a.md"].iter().all(|n| t.contains(n))), "{:?}", d);
    assert!(d.iter().any(|t| t == ".claude/rules/b.md = .claude/rules/c.md"), "{:?}", d);
}

#[test]
fn mirror_pair_alone_is_fine() {
    let f = fx();
    let body = "mirror body that is long enough to be compared as a whole file. ".repeat(5);
    put(&f.root.join("CLAUDE.md"), &body);
    put(&f.root.join("AGENTS.md"), &body);
    let v = run(&f, &[]);
    assert!(targets(&v, "findings", "duplicate").is_empty());
}

#[test]
fn overdue_tasks() {
    let f = fx();
    put(
        &f.root.join("TODO.md"),
        "- [ ] ship it due 2026-06-01\n- [x] done due 2026-01-01\n- [ ] later due: 2026-07-01\n- [ ] no keyword 2026-01-01\n\
         - [ ] report 2026-05-30 까지\n* [ ] obsidian \u{1F4C5} 2026-06-14\n- plain line due 2026-01-01\n",
    );
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "overdue"), vec!["2026-06-01", "2026-05-30", "2026-06-14"]);
}

#[test]
fn memory_folder_is_found() {
    let f = fx();
    let enc: String = f.root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mem = f.claude.join("projects").join(enc).join("memory");
    put(&mem.join("MEMORY.md"), "- [Note](note.md) hook\n- [Gone](gone.md) hook\n");
    put(&mem.join("note.md"), "---\nname: note\ndescription: x\n---\nSee [[other-note]] and `src/missing.rs`.\n");
    let v = run(&f, &[]);
    assert_eq!(v["scanned"]["memory"], 2);
    assert_eq!(targets(&v, "findings", "link"), vec!["gone.md"]);
}

#[test]
fn user_files_only_with_flag() {
    let f = fx();
    put(&f.claude.join("CLAUDE.md"), "[gone](nothere.md)\n");
    put(&f.claude.join("settings.json"), r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"node ~/.claude/hooks/gone.js"}]}]}}"#);
    put(&f.root.join("CLAUDE.md"), "fine\n");
    let v = run(&f, &[]);
    assert_eq!(v["findings"].as_array().unwrap().len(), 0);
    let v = run(&f, &["--user"]);
    assert_eq!(targets(&v, "findings", "link"), vec!["nothere.md"]);
    assert_eq!(targets(&v, "findings", "hook"), vec!["~/.claude/hooks/gone.js"]);
}

#[test]
fn ignore_file_hides_findings() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "[a](gone-a.md) [b](gone-b.md)\n");
    put(&f.root.join(".context-health-ignore"), "# known\nlink|CLAUDE.md|gone-a.md\n");
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "link"), vec!["gone-b.md"]);
    assert_eq!(v["ignored"], 1);
}

#[test]
fn score_uses_caps() {
    let f = fx();
    let links: String = (0..15).map(|i| format!("[x](gone{i}.md)\n")).collect();
    put(&f.root.join("CLAUDE.md"), &format!("{links}@missing-import.md\n"));
    let v = run(&f, &[]);
    assert_eq!(v["score"], 100 - 10 - 3);
    let link = v["deductions"].as_array().unwrap().iter().find(|d| d["kind"] == "link").unwrap();
    assert_eq!(link["count"], 15);
    assert_eq!(link["points"], 10.0);
}

#[test]
fn nested_and_gitignored_claude_files() {
    let f = fx();
    put(&f.root.join(".gitignore"), "build/\n");
    put(&f.root.join("app/CLAUDE.md"), "[gone](missing.md)\n");
    put(&f.root.join("build/CLAUDE.md"), "[gone](missing.md)\n");
    put(&f.root.join("node_modules/pkg/CLAUDE.md"), "[gone](missing.md)\n");
    put(&f.root.join("CLAUDE.local.md"), "[gone](local-missing.md)\n");
    put(&f.root.join(".gitignore"), "build/\nCLAUDE.local.md\n");
    let v = run(&f, &[]);
    let files: Vec<String> = v["findings"].as_array().unwrap().iter().map(|x| x["file"].as_str().unwrap().to_string()).collect();
    assert_eq!(files, vec!["CLAUDE.local.md", "app/CLAUDE.md"]);
}

#[test]
fn never_writes() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "[gone](missing.md)\n- [ ] x due 2020-01-01\n");
    put(&f.root.join(".claude/settings.json"), "{}");
    let snap = |dir: &Path| -> Vec<(PathBuf, SystemTime, u64)> {
        let mut v: Vec<_> = walk(dir).into_iter().map(|p| {
            let m = fs::metadata(&p).unwrap();
            (p, m.modified().unwrap(), m.len())
        }).collect();
        v.sort();
        v
    };
    let before = (snap(&f.root), snap(&f.home));
    run(&f, &["--user", "--all"]);
    assert_eq!(before, (snap(&f.root), snap(&f.home)));
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn bad_arguments_exit_2() {
    let bin = env!("CARGO_BIN_EXE_context-health");
    assert_eq!(Command::new(bin).arg("--nope").output().unwrap().status.code(), Some(2));
    assert_eq!(Command::new(bin).arg("Z:/surely/not/here").output().unwrap().status.code(), Some(2));
    assert_eq!(Command::new(bin).args([".", "--today", "2026-13-01"]).output().unwrap().status.code(), Some(2));
    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success() && String::from_utf8_lossy(&help.stdout).contains("Usage"));
}

fn bundled() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("bin").join("context-health.exe")
}

fn json_of(bin: &Path, f: &Fx, extra: &[&str]) -> Value {
    let out = Command::new(bin).env_remove("CODEX_HOME").arg(&f.root).arg("--json").arg("--home").arg(&f.home).arg("--claude-dir").arg(&f.claude).args(extra).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn bundled_binary_matches_source() {
    let f = fx();
    let body = "same file body that is long enough to be compared as a whole file. ".repeat(5);
    put(&f.root.join("src/main.rs"), "x");
    put(&f.root.join(".gitignore"), "out/\n");
    put(&f.root.join("CLAUDE.md"), "@docs/gone.md\n[a](docs/gone.md) `src/old.rs` `lib/x.rs` `out/r.json` `~/.env`\n");
    put(&f.root.join(".claude/settings.json"), r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"python .claude/hooks/gone.py"}]}]}}"#);
    put(&f.root.join(".claude/settings.local.json"), "{ bad");
    put(&f.root.join(".claude/rules/a.md"), &body);
    put(&f.root.join(".claude/rules/b.md"), &body);
    put(&f.root.join("TODO.md"), "- [ ] x due 2026-06-01\n");
    put(&f.root.join(".context-health-ignore"), "path|CLAUDE.md|src/old.rs\n");
    let args = ["--today", "2026-06-15"];
    let a = json_of(&bundled(), &f, &args);
    let b = json_of(Path::new(env!("CARGO_BIN_EXE_context-health")), &f, &args);
    assert_eq!(a, b, "bin/context-health.exe is out of date: run build-bin.ps1");
    assert!(a["findings"].as_array().unwrap().len() >= 6);
    let page = |bin: &Path, name: &str| {
        let out = f.root.parent().unwrap().join(name);
        let st = Command::new(bin).env_remove("CODEX_HOME").arg("report").arg(&f.root).args(["--today", "2026-06-15", "--lang", "ko", "--home"]).arg(&f.home).arg("--claude-dir").arg(&f.claude).arg("--out").arg(&out).status().unwrap();
        assert!(st.success());
        fs::read_to_string(out).unwrap()
    };
    assert_eq!(page(&bundled(), "a.html"), page(Path::new(env!("CARGO_BIN_EXE_context-health")), "b.html"), "bin/context-health.exe is out of date: run build-bin.ps1");
}

#[test]
fn bundled_binary_version() {
    let out = Command::new(bundled()).arg("--version").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), format!("context-health {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn default_date_is_local() {
    let f = fx();
    let ps = Command::new("powershell").args(["-NoProfile", "-Command", "Get-Date -Format yyyy-MM-dd"]).output().unwrap();
    let v = json_of(Path::new(env!("CARGO_BIN_EXE_context-health")), &f, &[]);
    assert_eq!(v["today"].as_str().unwrap(), String::from_utf8_lossy(&ps.stdout).trim());
}

fn session_line(kind: &str, ts: &str, content: &str) -> String {
    match kind {
        "user" => format!(r#"{{"type":"user","isSidechain":false,"timestamp":"{}","message":{{"role":"user","content":[{{"type":"text","text":"{}"}}]}}}}"#, ts, content),
        _ => format!(r#"{{"type":"assistant","isSidechain":false,"timestamp":"{}","message":{{"role":"assistant","content":[{{"type":"tool_use","name":"{}","input":{{}}}}]}}}}"#, ts, content),
    }
}

fn with_session(f: &Fx) -> PathBuf {
    let enc: String = f.root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let dir = f.claude.join("projects").join(enc);
    let lines = [
        session_line("user", "2026-06-10T01:00:00Z", "fix the login bug"),
        session_line("assistant", "2026-06-10T01:01:00Z", "Edit"),
        session_line("user", "2026-06-10T01:02:00Z", "<system-reminder>ignore me</system-reminder>"),
        session_line("user", "2026-06-10T01:03:00Z", "[Request interrupted by user]"),
        session_line("assistant", "2026-06-10T01:04:00Z", "Bash"),
        session_line("user", "2026-06-10T01:05:00Z", "no, the save button"),
        r#"{"type":"user","isMeta":true,"timestamp":"2026-06-10T01:06:00Z","message":{"role":"user","content":"meta text"}}"#.to_string(),
        r#"{"type":"user","isSidechain":true,"timestamp":"2026-06-10T01:07:00Z","message":{"role":"user","content":"subagent text"}}"#.to_string(),
    ];
    put(&dir.join("s1.jsonl"), &(lines.join("\n") + "\n"));
    dir
}

fn cmd(f: &Fx, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_context-health"))
        .env_remove("CODEX_HOME")
        .args(args)
        .arg(&f.root)
        .args(["--today", "2026-06-15", "--home"])
        .arg(&f.home)
        .arg("--claude-dir")
        .arg(&f.claude)
        .output()
        .unwrap()
}

#[test]
fn prepare_lists_start_files_and_sessions() {
    let f = fx();
    put(&f.claude.join("CLAUDE.md"), "Global rule.\n@~/.claude/extra.md\n");
    put(&f.claude.join("extra.md"), "Imported rule.\n");
    put(&f.claude.join("skills/s/SKILL.md"), "[a](gone.md)\n");
    put(&f.root.join("CLAUDE.md"), "Project rule.\n");
    put(&f.root.join(".claude/rules/scoped.md"), "---\npaths: src/**\n---\nOnly for src.\n");
    with_session(&f);
    let out = cmd(&f, &["prepare"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("start   [Claude Code] ~/.claude/CLAUDE.md"), "{}", text);
    assert!(text.contains("start   [Claude Code] ~/.claude/extra.md"), "{}", text);
    assert!(text.contains("start   [Claude Code] CLAUDE.md"), "{}", text);
    assert!(!text.contains("start   [Claude Code] .claude/rules/scoped.md"), "{}", text);
    assert!(!text.contains("gone.md"), "skills are only read with --user: {}", text);
    assert!(text.contains("2 user messages, 2 tool calls (Bash 1, Edit 1), 1 interrupts"), "{}", text);
    assert!(text.contains("> fix the login bug") && text.contains("> no, the save button"));
    assert!(!text.contains("ignore me") && !text.contains("meta text") && !text.contains("subagent text"));
}

#[test]
fn report_writes_one_page_with_analysis() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "Always answer in English.\n[a](docs/gone.md)\n");
    put(&f.claude.join("CLAUDE.md"), "Answer in Korean.\n");
    with_session(&f);
    let home = f.home.to_string_lossy().to_string();
    let analysis = serde_json::json!({
        "summary": "Two rules disagree.",
        "rules": [
            {"kind": "contradiction", "title": "Language differs", "places": ["CLAUDE.md:1", format!("{}\\.claude\\CLAUDE.md:1", home)], "detail": "Mail me at someone@example.com", "fix": "Pick one"},
            {"kind": "unnecessary", "title": "Old note", "places": ["CLAUDE.md:2"], "detail": "key sk-abcdefghijklmnopqrstuvwxyz123456", "fix": ""}
        ],
        "finding_notes": {"link|CLAUDE.md|docs/gone.md": "Restore the doc"},
        "usage": {"summary": "Short commands.", "points": [{"title": "Name the target", "detail": "Say which button."}]},
        "improvements": [{"priority": "high", "title": "Fix the language rule", "detail": "One place only."}],
        "prompt": "Please fix <these> rules"
    });
    let a = f.root.parent().unwrap().join("analysis.json");
    fs::write(&a, analysis.to_string()).unwrap();
    let page = f.root.parent().unwrap().join("out").join("report.html");
    let before: Vec<PathBuf> = walk(&f.root);
    let out = cmd(&f, &["report", "--lang", "en", "--analysis", a.to_str().unwrap(), "--out", page.to_str().unwrap()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(before, walk(&f.root));
    let html = fs::read_to_string(&page).unwrap();
    for want in ["Two rules disagree.", "Language differs", "Restore the doc", "Name the target", "Fix the language rule", "Please fix &lt;these&gt; rules", "Contradicting rules", "role=\"tablist\""] {
        assert!(html.contains(want), "missing {}", want);
    }
    assert!(html.contains("~\\.claude\\CLAUDE.md:1"));
    assert!(!html.contains("http://") && !html.contains("https://"), "the page must not load anything from the internet");
    assert!(!html.contains(&home) && !html.contains("someone@example.com") && !html.contains("sk-abcdefghijklmnopqrstuvwxyz123456"));
    assert!(html.contains("<td>Contradicting rules</td><td class=\"num\">1</td></tr>") && html.contains("<td>Unneeded or outdated rules</td><td class=\"num\">1</td></tr>"));
    let v = run(&f, &[]);
    assert_eq!(v["score"], 99);
    assert!(html.contains("data-count=\"99\"") && !html.contains("data-count=\"95\""), "the score holds only what the program counted: 100 - 1 link");
}

#[test]
fn report_in_korean_without_analysis() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "[a](docs/gone.md)\n");
    let page = f.root.parent().unwrap().join("r.html");
    let out = cmd(&f, &["report", "--lang", "ko", "--out", page.to_str().unwrap()]);
    assert!(out.status.success());
    let html = fs::read_to_string(&page).unwrap();
    assert!(html.contains("링크 대상 파일이 없습니다: docs/gone.md"));
    assert!(html.contains("찾은 문제") && !html.contains("깨진 참조"), "the count holds every finding, not only broken references");
    assert!(html.contains("에이전트가 이 부분을 분석하지 않았습니다."));
    assert!(html.contains("lang=\"ko\""));
}

#[test]
fn report_default_place_and_bad_analysis() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "x\n");
    let out = cmd(&f, &["report"]);
    assert!(out.status.success());
    let reports = f.home.join(".context-health");
    let files: Vec<_> = fs::read_dir(&reports).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(files, vec!["proj-2026-06-15.html".to_string()]);
    let bad = f.root.parent().unwrap().join("bad.json");
    fs::write(&bad, "{ nope").unwrap();
    assert_eq!(cmd(&f, &["report", "--analysis", bad.to_str().unwrap()]).status.code(), Some(2));
    assert_eq!(cmd(&f, &["report", "--lang", "fr"]).status.code(), Some(2));
}


fn tools_of(v: &Value) -> Vec<String> {
    v["tools"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect()
}

fn finding_tool(v: &Value, kind: &str, target: &str) -> String {
    v["findings"].as_array().unwrap().iter().find(|f| f["kind"] == kind && f["target"] == target).map(|f| f["tool"].as_str().unwrap().to_string()).unwrap_or_default()
}

#[test]
fn tools_are_found_and_can_be_chosen() {
    let f = fx();
    fs::remove_dir_all(&f.claude).unwrap();
    fs::create_dir_all(f.home.join(".codex")).unwrap();
    put(&f.root.join("AGENTS.md"), "[a](gone.md)\n");
    let v = run(&f, &[]);
    assert_eq!(tools_of(&v), vec!["Codex"]);
    assert_eq!(finding_tool(&v, "link", "gone.md"), "Codex");
    let v = run(&f, &["--tool", "antigravity,codex"]);
    assert_eq!(tools_of(&v), vec!["Codex", "Antigravity"]);
    assert_eq!(finding_tool(&v, "link", "gone.md"), "Codex, Antigravity");
    let bin = env!("CARGO_BIN_EXE_context-health");
    assert_eq!(Command::new(bin).args([".", "--tool", "cursor"]).output().unwrap().status.code(), Some(2));
}

#[test]
fn codex_files_hooks_and_sessions() {
    let f = fx();
    let codex = f.home.join(".codex");
    put(&codex.join("AGENTS.md"), "Global codex rule.\n[g](nothere.md)\n");
    put(&codex.join("config.toml"), "project_doc_fallback_filenames = [\"TEAM.md\"]\nproject_doc_max_bytes = 100\n");
    let hook = codex.join("hooks").join("gone.py").to_string_lossy().replace('\\', "/");
    put(&codex.join("hooks.json"), &format!(r#"{{"hooks":{{"PreToolUse":[{{"matcher":"Bash","hooks":[{{"type":"command","command":"python {}","timeout":5}}]}}]}}}}"#, hook));
    fs::create_dir_all(codex.join("hooks")).unwrap();
    put(&f.root.join("TEAM.md"), "[t](missing.md)\n");
    put(&f.root.join("AGENTS.md"), &"long codex instructions line\n".repeat(10));
    put(&f.root.join(".codex/config.toml"), "this is = = not toml\n");
    let cwd = f.root.to_string_lossy().replace('\\', "\\\\");
    let lines = [
        format!(r#"{{"timestamp":"2026-06-10T01:00:00Z","type":"session_meta","payload":{{"id":"s","cwd":"{}"}}}}"#, cwd),
        r#"{"timestamp":"2026-06-10T01:00:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>\nx</environment_context>"}]}}"#.to_string(),
        r#"{"timestamp":"2026-06-10T01:00:02Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"add a test for the parser"}]}}"#.to_string(),
        r#"{"timestamp":"2026-06-10T01:00:03Z","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{}"}}"#.to_string(),
        r#"{"timestamp":"2026-06-10T01:00:04Z","type":"event_msg","payload":{"type":"turn_aborted"}}"#.to_string(),
    ];
    put(&codex.join("sessions/2026/06/10/rollout-a.jsonl"), &(lines.join("\n") + "\n"));
    put(&codex.join("sessions/2026/06/10/rollout-other.jsonl"), "{\"timestamp\":\"2026-06-10T02:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"cwd\":\"C:\\\\elsewhere\"}}\n");
    let v = run(&f, &["--tool", "codex", "--user"]);
    assert!(has(&v, "findings", "link", "nothere.md"));
    assert!(has(&v, "findings", "link", "missing.md"), "fallback file names from config.toml are read");
    assert!(has(&v, "findings", "hook", &format!("{}", hook)));
    assert_eq!(finding_tool(&v, "hook", &hook), "Codex");
    assert!(v["findings"].as_array().unwrap().iter().any(|x| x["kind"] == "settings" && x["file"] == ".codex/config.toml"));
    assert!(has(&v, "findings", "size", "codex"));
    let out = cmd(&f, &["prepare", "--tool", "codex"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("start   [Codex] ~/.codex/AGENTS.md"), "{}", text);
    assert!(text.contains("[Codex] ~/.codex/hooks.json PreToolUse: python"), "{}", text);
    assert!(text.contains("Session 1 [Codex]") && text.contains("1 user messages, 1 tool calls (shell 1), 1 interrupts"), "{}", text);
    assert!(text.contains("> add a test for the parser") && !text.contains("environment_context"));
}

#[test]
fn gemini_files_hooks_and_sessions() {
    let f = fx();
    let gem = f.home.join(".gemini");
    put(&gem.join("GEMINI.md"), "Global gemini rule.\n");
    put(&gem.join("settings.json"), r#"{"hooks":{"BeforeTool":[{"matcher":"write_file","hooks":[{"type":"command","command":"node $GEMINI_PROJECT_DIR/.gemini/hooks/gone.js"}]}]},"mcpServers":{"x":{"command":"npx some/server.js"}}}"#);
    fs::create_dir_all(f.root.join(".gemini/hooks")).unwrap();
    put(&f.root.join("GEMINI.md"), "@./docs/gone.md\n");
    let chats = gem.join("tmp").join("proj");
    put(&chats.join(".project_root"), &f.root.to_string_lossy().to_lowercase());
    let lines = [
        r#"{"sessionId":"s","projectHash":"h","startTime":"2026-06-11T01:00:00Z","lastUpdated":"2026-06-11T01:05:00Z","kind":"main"}"#,
        r#"{"id":"1","timestamp":"2026-06-11T01:00:01Z","type":"user","content":[{"text":"rename the module"}]}"#,
        r#"{"id":"2","timestamp":"2026-06-11T01:00:02Z","type":"gemini","content":"ok","toolCalls":[{"name":"replace"},{"name":"read_file"}]}"#,
        r#"{"$set":{"lastUpdated":"2026-06-11T01:05:00Z"}}"#,
    ];
    put(&chats.join("chats").join("session-1.jsonl"), &(lines.join("\n") + "\n"));
    let v = run(&f, &["--tool", "gemini", "--user"]);
    assert!(has(&v, "findings", "import", "@./docs/gone.md"));
    assert_eq!(finding_tool(&v, "import", "@./docs/gone.md"), "Gemini CLI");
    assert!(has(&v, "findings", "hook", "$GEMINI_PROJECT_DIR/.gemini/hooks/gone.js"));
    assert!(!has(&v, "findings", "hook", "some/server.js"), "MCP commands are not hooks");
    let out = cmd(&f, &["prepare", "--tool", "gemini"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("start   [Gemini CLI] ~/.gemini/GEMINI.md"), "{}", text);
    assert!(text.contains("Session 1 [Gemini CLI]") && text.contains("1 user messages, 2 tool calls"), "{}", text);
}

#[test]
fn antigravity_rules_hooks_and_sessions() {
    let f = fx();
    let gem = f.home.join(".gemini");
    put(&f.root.join(".agents/rules/plain.md"), "No frontmatter here.\n");
    put(&f.root.join(".agents/rules/camel.md"), "---\ntrigger: alwaysOn\n---\nx\n");
    put(&f.root.join(".agents/rules/ok.md"), "---\ntrigger: always_on\n---\nAlways.\n");
    put(&f.root.join(".agents/rules/decide.md"), "---\ntrigger: model_decision\n---\nNeeds a description.\n");
    let hook = gem.join("config").join("hooks").join("gone.py").to_string_lossy().replace('\\', "/");
    put(&gem.join("config/hooks.json"), &format!(r#"{{"status":{{"Stop":[{{"type":"command","command":"python {}"}}],"PreToolUse":[{{"matcher":"run_command","hooks":[{{"type":"command","command":"echo hi"}}]}}]}}}}"#, hook));
    fs::create_dir_all(gem.join("config/hooks")).unwrap();
    let ws = f.root.to_string_lossy().replace('\\', "\\\\");
    put(&gem.join("antigravity-cli/history.jsonl"), &format!("{{\"display\":\"x\",\"timestamp\":1,\"workspace\":\"{}\",\"conversationId\":\"c1\"}}\n", ws));
    let lines = [
        r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-06-12T01:00:00Z","content":"fix the build"}"#,
        r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-06-12T01:00:05Z","tool_calls":[{"name":"run_command","args":{}}]}"#,
    ];
    put(&gem.join("antigravity-cli/brain/c1/.system_generated/logs/transcript.jsonl"), &(lines.join("\n") + "\n"));
    let v = run(&f, &["--tool", "antigravity", "--user"]);
    let formats: Vec<String> = v["findings"].as_array().unwrap().iter().filter(|x| x["kind"] == "format").map(|x| x["file"].as_str().unwrap().to_string()).collect();
    assert_eq!(formats, vec![".agents/rules/camel.md", ".agents/rules/decide.md", ".agents/rules/plain.md"]);
    assert!(has(&v, "findings", "hook", &hook));
    let out = cmd(&f, &["prepare", "--tool", "antigravity"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("start   [Antigravity] .agents/rules/ok.md"), "{}", text);
    assert!(!text.contains("start   [Antigravity] .agents/rules/plain.md"), "{}", text);
    assert!(text.contains("Session 1 [Antigravity]") && text.contains("1 user messages, 1 tool calls (run_command 1)"), "{}", text);
}

#[test]
fn copies_for_different_tools_that_differ() {
    let f = fx();
    let base = "Run the tests before every commit please.\nWrite short answers in plain words always.\nNever push to the main branch directly.\nKeep secrets out of the repository files.\nAsk before deleting any file or folder.\n";
    put(&f.root.join("CLAUDE.md"), &format!("{}Use the staging server for demos only.\n", base));
    put(&f.root.join("AGENTS.md"), base);
    let v = run(&f, &["--tool", "claude,codex"]);
    assert_eq!(targets(&v, "findings", "drift"), vec!["CLAUDE.md"], "{}", v);
    let page = f.root.parent().unwrap().join("drift.html");
    assert!(cmd(&f, &["report", "--tool", "claude,codex", "--lang", "ko", "--out", page.to_str().unwrap()]).status.success());
    assert!(fs::read_to_string(&page).unwrap().contains("이 파일에만 0줄, 사본에만 1줄"));
    let v = run(&f, &["--tool", "claude"]);
    assert!(targets(&v, "findings", "drift").is_empty(), "one tool only: no drift check");
    put(&f.root.join("AGENTS.md"), &format!("{}Use the staging server for demos only.\n", base));
    let v = run(&f, &["--tool", "claude,codex"]);
    assert!(targets(&v, "findings", "drift").is_empty(), "identical copies are fine");
}

#[test]
fn report_shows_tool_column_only_for_many_tools() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "[a](gone.md)\n");
    let one = f.root.parent().unwrap().join("one.html");
    assert!(cmd(&f, &["report", "--tool", "claude", "--out", one.to_str().unwrap()]).status.success());
    let html = fs::read_to_string(&one).unwrap();
    assert!(!html.contains("<th><button>Tool</button></th>"));
    let two = f.root.parent().unwrap().join("two.html");
    assert!(cmd(&f, &["report", "--tool", "claude,codex", "--out", two.to_str().unwrap()]).status.success());
    let html = fs::read_to_string(&two).unwrap();
    assert!(html.contains("<th><button>Tool</button></th>") && html.contains("<td>Claude Code</td>"));
}

#[test]
fn absolute_paths_are_checked_on_every_line() {
    let f = fx();
    let base = f.root.join("store");
    fs::create_dir_all(base.join("My Docs")).unwrap();
    put(&base.join("tool.exe"), "x");
    let b = base.display().to_string();
    let fwd = b.replace('\\', "/");
    put(
        &f.root.join("CLAUDE.md"),
        &format!(
            "결과는 `{b}\\made.json`에 저장한다.\n\n\
             Reports are written to {b}\\out.txt every day.\n\n\
             The folder `{b}\\nodir` holds notes.\n\n\
             Slash form {fwd}/plain-gone/deep is here.\n\n\
             Run `python {b}\\run.py --fast` first.\n\n\
             자료는 {b}\\My Docs에 있고 도구는 `{b}\\tool.exe --x 1`이다.\n\n\
             This tool is used to read `{b}\\used.md`.\n\n\
             Placeholder `{b}\\<name>\\x.md` and {b}\\*.md.\n"
        ),
    );
    let v = run(&f, &["--tool", "claude"]);
    let want: Vec<String> = ["\\made.json", "\\out.txt", "\\nodir", "", "\\run.py", "\\used.md"].iter().map(|t| if t.is_empty() { format!("{fwd}/plain-gone/deep") } else { format!("{b}{t}") }).collect();
    assert_eq!(targets(&v, "findings", "path"), want);
    assert!(targets(&v, "unclear", "path").is_empty(), "{}", v["unclear"]);
}

#[test]
fn removed_paths_are_old_records() {
    let f = fx();
    let base = f.root.join("store");
    fs::create_dir_all(&base).unwrap();
    let b = base.display().to_string();
    put(
        &f.root.join("CLAUDE.md"),
        &format!("`{b}\\old-dir` was deleted last week.\n\n옛 자리 {b}\\before.md 에서 옮겼다.\n\n- Item one was removed\n- Read `{b}\\now.md` first\n\n`{b}\\both.md` was removed.\n\nOpen `{b}\\both.md` now.\n"),
    );
    let v = run(&f, &["--tool", "claude"]);
    assert_eq!(targets(&v, "old_records", "path"), vec![format!("{b}\\old-dir"), format!("{b}\\before.md")]);
    assert_eq!(targets(&v, "findings", "path"), vec![format!("{b}\\now.md"), format!("{b}\\both.md")]);
    assert_eq!(v["score"], 98);
}

#[test]
fn links_and_imports_are_checked_on_lines_with_common_words() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "- [Notes](gone.md) — 결과를 저장하고 생성하는 법\n\n@docs/none.md is created by hand\n");
    let v = run(&f, &["--tool", "claude"]);
    assert_eq!(targets(&v, "findings", "link"), vec!["gone.md"]);
    assert_eq!(targets(&v, "findings", "import"), vec!["@docs/none.md"]);
}

#[test]
fn absolute_paths_in_code_blocks_are_unclear() {
    let f = fx();
    fs::create_dir_all(f.root.join("store")).unwrap();
    let p = f.root.join("store").join("fenced.py").display().to_string();
    put(&f.root.join("CLAUDE.md"), &format!("```\npython {p} --go\n```\n"));
    let v = run(&f, &["--tool", "claude"]);
    assert_eq!(targets(&v, "unclear", "path"), vec![p]);
    assert_eq!(v["score"], 100);
}

#[test]
fn report_says_how_many_files_were_read() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "Rule one.\n");
    put(&f.root.join("sub/CLAUDE.md"), "Rule two.\n");
    put(&f.root.join(".claude/rules/a.md"), "Rule three.\n");
    let dir = f.root.parent().unwrap().to_path_buf();
    let page = |read: Value, name: &str| {
        let a = dir.join("a.json");
        let rules = serde_json::json!([{"kind": "contradiction", "title": "t", "places": ["CLAUDE.md:1"], "detail": "d", "fix": "f"}]);
        fs::write(&a, serde_json::json!({"read": read, "summary": "ok", "rules": rules}).to_string()).unwrap();
        let out = dir.join(name);
        let run = cmd(&f, &["report", "--tool", "claude", "--lang", "ko", "--analysis", a.to_str().unwrap(), "--out", out.to_str().unwrap()]);
        assert!(run.status.success());
        (fs::read_to_string(out).unwrap(), String::from_utf8_lossy(&run.stdout).to_string())
    };
    let full = f.root.join("sub").join("CLAUDE.md").display().to_string();
    let (html, text) = page(serde_json::json!(["CLAUDE.md", full, "not/in/list.md"]), "part.html");
    let at = html.find("읽음 2 / 전체 3").expect("read line");
    assert!(at < html.find("<h1").unwrap(), "the read line is above the title");
    assert!(html.contains("읽지 않은 파일: <code>.claude/rules/a.md</code>"));
    assert!(html.contains("data-count=\"100\""), "a rule found by reading does not change the counted score");
    assert!(text.contains("Read 2 of 3 files.") && text.contains("Counted score: 100/100") && text.contains("not in the score: 1"), "{}", text);
    let (html, _) = page(serde_json::json!(["CLAUDE.md", "sub/CLAUDE.md", ".claude\\rules\\a.md"]), "all.html");
    assert!(html.contains("읽음 3 / 전체 3") && !html.contains("읽지 않은 파일:"));
}

fn claude_log(f: &Fx, name: &str, lines: &[String]) {
    let enc: String = f.root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    put(&f.claude.join("projects").join(enc).join(name), &(lines.join("\n") + "\n"));
}

fn queued(ts: &str, mode: &str, origin: &str, text: &str) -> String {
    format!(r#"{{"type":"attachment","timestamp":"{ts}","attachment":{{"type":"queued_command","commandMode":"{mode}","origin":{{"kind":"{origin}"}},"prompt":"{text}"}}}}"#)
}

fn digest(f: &Fx) -> String {
    String::from_utf8_lossy(&cmd(f, &["prepare", "--tool", "claude"]).stdout).to_string()
}

#[test]
fn messages_sent_while_working_are_counted_and_notices_are_not() {
    let f = fx();
    let ts = "2026-06-10T01:00:00Z";
    let notice = |n: usize| session_line("user", ts, &format!("automatic text number {n} that starts with the same words every time"));
    claude_log(
        &f,
        "s.jsonl",
        &[
            session_line("user", ts, "start the work"),
            queued(ts, "prompt", "human", "also change the title"),
            queued(ts, "task-notification", "task-notification", "<task-notification>done</task-notification>"),
            queued(ts, "prompt", "peer", "text from another session"),
            format!(r#"{{"type":"user","timestamp":"{ts}","origin":{{"kind":"task-notification"}},"message":{{"role":"user","content":"scheduled check says hello"}}}}"#),
            session_line("user", ts, "[Image #1] sample words after a picture"),
            session_line("user", ts, "[Image: source: x.png]"),
            notice(5),
            notice(15),
            notice(120),
        ],
    );
    claude_log(&f, "script.jsonl", &[format!(r#"{{"type":"user","entrypoint":"sdk-cli","timestamp":"{ts}","message":{{"role":"user","content":"run by a script"}}}}"#)]);
    let text = digest(&f);
    assert!(text.contains("== Recent sessions (1) =="), "{}", text);
    assert!(text.contains("3 user messages") && text.contains("6 automatic messages left out"), "{}", text);
    assert!(text.contains("> also change the title") && text.contains("> [Image #1] sample words after a picture"), "{}", text);
    assert!(!text.contains("text from another session") && !text.contains("scheduled check") && !text.contains("run by a script"), "{}", text);
    assert!(text.contains("counted as automatic (3 times here): automatic text number 5"), "{}", text);
}

#[test]
fn long_sessions_show_the_first_and_the_latest_messages() {
    let f = fx();
    let lines: Vec<String> = (1..=60).map(|i| session_line("user", "2026-06-10T01:00:00Z", &format!("msg-{i}-end"))).collect();
    claude_log(&f, "s.jsonl", &lines);
    let text = digest(&f);
    assert!(text.contains("msg-1-end") && text.contains("msg-10-end") && text.contains("msg-31-end") && text.contains("msg-60-end"), "{}", text);
    assert!(!text.contains("msg-11-end") && !text.contains("msg-30-end") && text.contains("(20 messages in the middle not shown)"), "{}", text);
}

#[test]
fn linked_folders_are_counted_once() {
    let f = fx();
    let body = "---\nname: s\ndescription: x\n---\n[a](gone.md)\n".to_string() + &"same skill body that is long enough to be compared as a whole file. ".repeat(5);
    put(&f.root.join("CLAUDE.md"), "ok\n");
    put(&f.root.join(".agents/skills/s/SKILL.md"), &body);
    fs::create_dir_all(f.root.join(".claude")).unwrap();
    let made = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(f.root.join(".claude").join("skills")).arg(f.root.join(".agents").join("skills")).output().unwrap();
    assert!(made.status.success());
    let one = run(&f, &["--tool", "claude"]);
    let all = run(&f, &["--tool", "claude,codex,gemini"]);
    assert_eq!(targets(&all, "findings", "link"), vec!["gone.md"]);
    assert!(targets(&all, "findings", "duplicate").is_empty(), "{}", all["findings"]);
    assert_eq!(one["score"], all["score"]);
    assert_eq!(all["scanned"]["rules"], 2);
}

#[test]
fn short_due_dates() {
    let f = fx();
    put(
        &f.root.join("TODO.md"),
        "- [ ] a 6/14까지\n- [ ] b 6/15까지\n- [ ] c 6/1(월) 18:00까지\n- [ ] d 기한: 5/30\n- [ ] e 1/5까지\n- [ ] f 12/20까지\n- [ ] g 5월 2일까지\n- [ ] h 2027/1/2까지\n- [ ] i 6/1 회의 정리\n- [x] j 6/1까지\n- [ ] k src/6/1까지\n",
    );
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "overdue"), vec!["2026-06-14", "2026-06-01", "2026-05-30", "2026-01-05", "2026-05-02"]);
    let jan = json_of(Path::new(env!("CARGO_BIN_EXE_context-health")), &f, &["--today", "2027-01-03"]);
    assert!(has(&jan, "findings", "overdue", "2026-12-20") && !has(&jan, "findings", "overdue", "2027-01-05"));
}

#[test]
fn memory_index_that_is_cut_off() {
    let f = fx();
    let enc: String = f.root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let index = f.claude.join("projects").join(enc).join("memory").join("MEMORY.md");
    let size = |text: &str| {
        put(&index, text);
        targets(&run(&f, &[]), "findings", "size")
    };
    assert!(size(&"가나다라마바사아자차\n".repeat(150)).is_empty());
    assert!(size(&format!("{}\n", "가".repeat(24_000))).is_empty(), "the limit is in characters, not bytes");
    assert_eq!(size(&format!("{}\n", "a".repeat(26_000))), vec!["memory"]);
    assert_eq!(size(&"- line\n".repeat(201)), vec!["memory"]);
}

#[test]
fn long_summary_is_cut_in_the_title() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "x\n");
    let long = "Many `rules` need work today. ".repeat(12);
    let a = f.root.parent().unwrap().join("a.json");
    fs::write(&a, serde_json::json!({"summary": long}).to_string()).unwrap();
    let page = f.root.parent().unwrap().join("t.html");
    assert!(cmd(&f, &["report", "--analysis", a.to_str().unwrap(), "--out", page.to_str().unwrap()]).status.success());
    let html = fs::read_to_string(&page).unwrap();
    let h1 = html.split("<h1").nth(1).unwrap().split("</h1>").next().unwrap().split('>').nth(1).unwrap();
    assert!(h1.chars().count() <= 80 && h1.ends_with('…'), "{}", h1);
    assert!(html.matches("need work today").count() >= 12, "the whole summary is still on the page");
}

#[test]
fn skill_text_has_the_three_contradiction_questions() {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("SKILL.md")).unwrap();
    for want in ["Does the same session read both lines?", "did you open it and see what it really does?", "Which line is the later decision?", "\"read\": ["] {
        assert!(text.contains(want), "missing {}", want);
    }
}

#[test]
fn until_a_date_that_is_already_done_is_not_a_due_date() {
    let f = fx();
    put(
        &f.root.join("TODO.md"),
        "- [ ] 별 그림: 6/3까지 완성함\n- [ ] 6/4까지 모은 조개 씻기\n- [ ] 둥근 달 6/5까지 반영\n- [ ] 색: 달 6/5까지 반영(초록), 다음은 해\n- [ ] 2026-06-04까지 확인한 별 옮기기\n\
         - [ ] 종이 연 6/10까지 접기\n- [ ] 6/9까지 반영하기\n- [ ] 6/8까지 색칠해야 함\n- [ ] 6/7까지 필요한 풀 고르기\n- [ ] 2026-06-06까지 색칠\n",
    );
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "findings", "overdue"), vec!["2026-06-10", "2026-06-09", "2026-06-08", "2026-06-07", "2026-06-06"]);
}

#[test]
fn finished_tasks_are_old_records() {
    let f = fx();
    fs::create_dir_all(f.root.join("store")).unwrap();
    let b = f.root.join("store").display().to_string();
    put(&f.root.join("TODO.md"), &format!("- [x] `{b}\\done.md` 정리\n- [X] [글](gone.md) 쓰기\n- [ ] `{b}\\open.md` 정리\n"));
    let v = run(&f, &[]);
    assert_eq!(targets(&v, "old_records", "path"), vec![format!("{b}\\done.md")]);
    assert_eq!(targets(&v, "old_records", "link"), vec!["gone.md"]);
    assert_eq!(targets(&v, "findings", "path"), vec![format!("{b}\\open.md")]);
}

#[test]
fn particles_are_not_part_of_a_missing_path() {
    let f = fx();
    fs::create_dir_all(f.root.join("store")).unwrap();
    let b = f.root.join("store").display().to_string();
    put(&f.root.join("CLAUDE.md"), &format!("옛 자리는 C:\\Windows\\옛폴더는 지웠다\n\n지금은 {b}\\새폴더가 맞다.\n\n기록은 {b}\\기록장은 여기.\n\n이름은 {b}\\회의 이다.\n\n자료는 {b}\\old에서 읽는다.\n"));
    let v = run(&f, &["--tool", "claude"]);
    assert_eq!(targets(&v, "old_records", "path"), vec!["C:\\Windows\\옛폴더"]);
    assert_eq!(targets(&v, "findings", "path"), vec![format!("{b}\\새폴더"), format!("{b}\\기록장"), format!("{b}\\회의"), format!("{b}\\old")]);
}

#[test]
fn instruction_files_in_the_folders_above() {
    let f = fx();
    let top = f.root.join("team");
    let low = top.join("app");
    fs::create_dir_all(&low).unwrap();
    fs::create_dir_all(top.join(".git")).unwrap();
    put(&f.root.join("CLAUDE.md"), "Top rule.\n[a](above-gone.md)\n");
    put(&f.root.join("AGENTS.md"), "above the git root\n");
    put(&f.root.join("GEMINI.md"), "above the git root\n");
    put(&top.join("CLAUDE.md"), "skip me\n");
    put(&top.join("AGENTS.md"), "team codex\n");
    put(&top.join("GEMINI.md"), "team gemini\n");
    put(&top.join(".claude/rules/r.md"), "team rule\n");
    put(&low.join("CLAUDE.md"), "app\n");
    put(&f.claude.join("settings.json"), r#"{"claudeMdExcludes":["**/team/CLAUDE.md"]}"#);
    let deep = Fx { _tmp: tempfile::tempdir().unwrap(), root: low, home: f.home.clone(), claude: f.claude.clone() };
    let v = run(&deep, &["--tool", "claude,codex,gemini"]);
    assert!(has(&v, "findings", "link", "above-gone.md"), "{}", v);
    assert!(v["findings"].as_array().unwrap().iter().any(|x| x["file"] == "../../CLAUDE.md"), "{}", v);
    let text = String::from_utf8_lossy(&cmd(&deep, &["prepare", "--tool", "claude,codex,gemini"]).stdout).to_string();
    for want in ["[Claude Code] ../../CLAUDE.md", "[Claude Code] ../.claude/rules/r.md", "[Codex] ../AGENTS.md", "[Gemini CLI] ../GEMINI.md", "[Claude Code] CLAUDE.md"] {
        assert!(text.contains(&format!("start   {}", want)), "missing {}: {}", want, text);
    }
    for not in ["] ../CLAUDE.md", "] ../../AGENTS.md", "] ../../GEMINI.md"] {
        assert!(!text.contains(not), "{}: {}", not, text);
    }
}

#[test]
fn another_claude_folder_above_the_project_is_read() {
    let f = fx();
    let low = f.home.join("work").join("app");
    put(&low.join("CLAUDE.md"), "app\n");
    put(&f.claude.join("CLAUDE.md"), "[a](home-gone.md)\n");
    put(&f.claude.join("rules/r.md"), "rule\n");
    fs::create_dir_all(f.claude.join("projects")).unwrap();
    let list = |config: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_context-health")).arg(&low).args(["--json", "--tool", "claude", "--home"]).arg(&f.home).arg("--claude-dir").arg(config).output().unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(list(&f.claude)["scanned"]["rules"], 1, "the config folder itself is read only with --user");
    let other = f.home.join("other-config");
    put(&other.join("settings.json"), &fs::read_to_string(f.claude.join("settings.local.json")).unwrap());
    let v = list(&other);
    assert_eq!(v["scanned"]["rules"], 3);
    assert!(has(&v, "findings", "link", "home-gone.md"));
}

const CONTEXT: &str = "## Context Usage\n\n**Model:** some-model  \n**Tokens:** 50k / 200k (25%)\n\n### Estimated usage by category\n\n| Category | Tokens | Percentage |\n|----------|--------|------------|\n| System prompt | 5k | 2.5% |\n| MCP tools (deferred) | 7k | 3.5% |\n| Memory files | 10k | 5.0% |\n| Free space | 150k | 75.0% |\n\n### Memory Files\n\n| Type | Path | Tokens |\n|------|------|--------|\n| Project | C:\\x\\CLAUDE.md | 1k |\n\n### Skills\n\n| Skill | Source | Tokens |\n|-------|--------|--------|\n| long-one | User | < 20 |\n| short-one | Project | < 20 |\n| kept-one | User | ~100 |\n| elsewhere | Plugin | < 20 |\n";

#[test]
fn context_file_is_shown_in_the_report() {
    let f = fx();
    let skill = |name: &str, text: &str| format!("---\nname: {name}\ndescription: {text}\n---\nx\n");
    put(&f.root.join("CLAUDE.md"), "x\n");
    put(&f.claude.join("skills/long_one/SKILL.md"), &skill("long-one", &">-\n  many words here ".repeat(1).trim_end().to_string().replace("many words here", &"many words here ".repeat(12))));
    put(&f.root.join(".claude/skills/short-one/SKILL.md"), &skill("short-one", "Short text."));
    put(&f.claude.join("skills/kept-one/SKILL.md"), &skill("kept-one", &"many words here ".repeat(12)));
    let dir = f.root.parent().unwrap().to_path_buf();
    let page = |bytes: Option<Vec<u8>>, name: &str| {
        let out = dir.join(name);
        let ctx = dir.join("context.txt");
        let mut args = vec!["report", "--tool", "claude", "--lang", "ko", "--out", out.to_str().unwrap()];
        if let Some(b) = bytes {
            fs::write(&ctx, b).unwrap();
            args.extend(["--context", ctx.to_str().unwrap()]);
        }
        let run = cmd(&f, &args);
        assert!(run.status.success());
        (fs::read_to_string(&out).unwrap(), String::from_utf8_lossy(&run.stdout).to_string())
    };
    let (html, _) = page(Some(CONTEXT.as_bytes().to_vec()), "a.html");
    assert!(html.contains("50k / 200k (25%)") && html.contains("<tr><td>Memory files</td><td class=\"num\">10k</td><td class=\"num\">5.0%</td></tr>"));
    assert!(!html.contains("Free space"));
    assert!(html.contains("목록에 있는 스킬 4개. 자리가 모자라 설명이 빠진 스킬 적어도 1개.") && html.contains("스킬이 1개 더 있으나"));
    let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain(CONTEXT.encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
    assert!(page(Some(wide), "b.html").0.contains("50k / 200k (25%)"));
    let (html, said) = page(Some(b"I cannot find that file.".to_vec()), "c.html");
    assert!(!html.contains("세션이 시작할 때 차지하는 양") && said.contains("was not used") && said.contains("Counted score"));
    assert!(!page(None, "d.html").0.contains("세션이 시작할 때 차지하는 양"));
}

#[test]
fn group_checks_every_project_like_single_runs() {
    let f = fx();
    put(&f.root.join(".gitignore"), "/one/\n/two/\n");
    put(&f.root.join("CLAUDE.md"), "top\n");
    fs::create_dir_all(f.root.join(".git")).unwrap();
    fs::create_dir_all(f.root.join("one/.git")).unwrap();
    put(&f.root.join("one/CLAUDE.md"), "[a](gone.md)\n");
    put(&f.root.join("one/docs/CLAUDE.md"), "part of one\n");
    put(&f.root.join("two/AGENTS.md"), "x\n");
    fs::create_dir_all(f.root.join("two/repo/.git")).unwrap();
    fs::create_dir_all(f.root.join("plain")).unwrap();
    put(&f.root.join("node_modules/p/CLAUDE.md"), "no\n");
    let bin = env!("CARGO_BIN_EXE_context-health");
    let base = |c: &mut Command| {
        c.env_remove("CODEX_HOME").args(["--json", "--today", "2026-06-15", "--home"]).arg(&f.home).arg("--claude-dir").arg(&f.claude);
    };
    let mut c = Command::new(bin);
    base(c.arg("--group").arg(&f.root));
    let v: Value = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
    let rows = v["projects"].as_array().unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r["folder"].as_str().unwrap()).collect();
    assert_eq!(names, vec![".", "one", "two", "two/repo"]);
    for r in rows {
        let mut c = Command::new(bin);
        base(c.arg(f.root.join(r["folder"].as_str().unwrap())));
        let one: Value = serde_json::from_slice(&c.output().unwrap().stdout).unwrap();
        assert_eq!(r["score"], one["score"]);
        assert_eq!(r["findings"], one["findings"].as_array().unwrap().len());
        assert_eq!(r["old_records"], one["old_records"].as_array().unwrap().len());
        assert_eq!(r["files_to_read"], one["scanned"]["files_to_read"]);
    }
    assert_eq!(rows[1]["score"], 99);
    assert_eq!(Command::new(bin).args(["prepare", "--group", "."]).output().unwrap().status.code(), Some(2));
}

#[test]
fn claude_reads_agents_md_when_there_is_no_claude_md() {
    let f = fx();
    let low = f.root.join("app");
    put(&f.root.join("AGENTS.md"), "above\n");
    put(&low.join("AGENTS.md"), "@gone.md\n");
    put(&low.join("sub/AGENTS.md"), "sub\n");
    put(&low.join(".agents/AGENTS.md"), "other tool\n");
    let deep = Fx { _tmp: tempfile::tempdir().unwrap(), root: low.clone(), home: f.home.clone(), claude: f.claude.clone() };
    let text = || String::from_utf8_lossy(&cmd(&deep, &["prepare", "--tool", "claude"]).stdout).to_string();
    let alone = text();
    assert!(alone.contains("start   [Claude Code] AGENTS.md") && alone.contains("start   [Claude Code] ../AGENTS.md"), "{}", alone);
    assert!(!alone.contains("start   [Claude Code] sub/AGENTS.md") && !alone.contains("[Claude Code] .agents/AGENTS.md"), "{}", alone);
    assert_eq!(targets(&run(&deep, &["--tool", "claude"]), "findings", "import"), vec!["@gone.md"]);
    put(&f.root.join("CLAUDE.local.md"), "mine\n");
    let stopped = text();
    assert!(!stopped.contains("[Claude Code] AGENTS.md") && !stopped.contains("start   [] AGENTS.md"), "a CLAUDE.local.md above stops it: {}", stopped);
    put(&f.claude.join("settings.json"), r#"{"pluginConfigs":{"cc-plugin-agents-md@builtin":{"options":{"instructionFiles":"claude-md-and-agents-md"}}}}"#);
    assert!(text().contains("start   [Claude Code] AGENTS.md"));
}

#[link(name = "kernel32")]
extern "system" {
    fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
}

fn short_name(p: &Path) -> Option<String> {
    let long: Vec<u16> = p.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(long.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let short = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    let last = Path::new(&short).file_name()?.to_string_lossy().to_string();
    last.contains('~').then_some(short)
}

#[test]
fn short_windows_names_are_found() {
    let f = fx();
    let long = f.root.join("sample folder with a long name");
    put(&long.join("My Docs").join("real.md"), "x");
    let Some(b) = short_name(&long) else {
        eprintln!("skipped: this disk makes no short names");
        return;
    };
    put(
        &f.root.join("CLAUDE.md"),
        &format!("Read `{b}\\My Docs\\real.md` first.\n\nPlain {b}\\My Docs is here.\n\n자리는 {b}에 있다.\n\nRun `{b}\\My Docs\\real.md --now`.\n\nGone `{b}\\My Docs\\none.md`.\n\nPlain {b}\\nodir too.\n"),
    );
    let v = run(&f, &["--tool", "claude"]);
    assert_eq!(targets(&v, "findings", "path"), vec![format!("{b}\\My Docs\\none.md"), format!("{b}\\nodir")]);
    assert!(targets(&v, "unclear", "path").is_empty(), "{}", v["unclear"]);
}
