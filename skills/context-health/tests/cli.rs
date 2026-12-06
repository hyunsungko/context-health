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
    Fx { _tmp: tmp, root, home, claude }
}

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn run(f: &Fx, extra: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_context-health"))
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
         Placeholder `src/<name>.rs` and `logs/YYYY-MM-DD.md` and `src/*.rs`.\n\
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
    let out = Command::new(bin).arg(&f.root).arg("--json").arg("--home").arg(&f.home).arg("--claude-dir").arg(&f.claude).args(extra).output().unwrap();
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
        let st = Command::new(bin).arg("report").arg(&f.root).args(["--today", "2026-06-15", "--lang", "ko", "--home"]).arg(&f.home).arg("--claude-dir").arg(&f.claude).arg("--out").arg(&out).status().unwrap();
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
    assert!(text.contains("start   ~/.claude/CLAUDE.md"), "{}", text);
    assert!(text.contains("start   ~/.claude/extra.md"), "{}", text);
    assert!(text.contains("start   CLAUDE.md"), "{}", text);
    assert!(!text.contains("start   .claude/rules/scoped.md"), "{}", text);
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
    assert!(html.contains(r#"<td class="num">2</td><td class="num">1</td><td class="num">1</td><td class="num">10</td><td class="num">90</td>"#) || html.contains("data-w=\"80\""));
    let v = run(&f, &[]);
    assert_eq!(v["score"], 99);
    assert!(html.contains("data-count=\"95\""), "score should be 100 - 1 link - 3 contradiction - 1 unneeded = 95");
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
    assert!(html.contains("Claude가 이 부분을 분석하지 않았습니다."));
    assert!(html.contains("lang=\"ko\""));
}

#[test]
fn report_default_place_and_bad_analysis() {
    let f = fx();
    put(&f.root.join("CLAUDE.md"), "x\n");
    let out = cmd(&f, &["report"]);
    assert!(out.status.success());
    let reports = f.claude.join("context-health");
    let files: Vec<_> = fs::read_dir(&reports).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(files, vec!["proj-2026-06-15.html".to_string()]);
    let bad = f.root.parent().unwrap().join("bad.json");
    fs::write(&bad, "{ nope").unwrap();
    assert_eq!(cmd(&f, &["report", "--analysis", bad.to_str().unwrap()]).status.code(), Some(2));
    assert_eq!(cmd(&f, &["report", "--lang", "fr"]).status.code(), Some(2));
}
