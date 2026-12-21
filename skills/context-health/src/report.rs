use crate::checks::{display, Finding, MEMORY_CHARS, MEMORY_LINES};
use crate::scope::{labels, read_text, real, Scope};
use crate::context::Loaded;
use crate::sessions::Stats;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Analysis {
    pub read: Vec<String>,
    pub summary: String,
    pub rules: Vec<RuleItem>,
    pub finding_notes: BTreeMap<String, String>,
    pub usage: Usage,
    pub improvements: Vec<Improvement>,
    pub prompt: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RuleItem {
    pub kind: String,
    pub title: String,
    pub places: Vec<String>,
    pub detail: String,
    pub fix: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Usage {
    pub summary: String,
    pub points: Vec<Point>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Point {
    pub title: String,
    pub detail: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Improvement {
    pub priority: String,
    pub title: String,
    pub detail: String,
}

#[derive(Serialize)]
pub struct StartFile {
    pub tool: String,
    pub path: String,
    #[serde(skip)]
    pub full: PathBuf,
    pub lines: usize,
    pub chars: usize,
}

pub struct Category {
    pub key: &'static str,
    pub found: usize,
    pub points: f64,
    pub max: f64,
}

impl Category {
    pub fn score(&self) -> i64 {
        (100.0 * (1.0 - self.points / self.max)).round() as i64
    }
}

const KINDS: [(&str, &str, f64, f64); 10] = [
    ("references", "import", 3.0, 15.0),
    ("references", "link", 1.0, 10.0),
    ("references", "path", 1.0, 10.0),
    ("hooks", "hook", 3.0, 15.0),
    ("hooks", "settings", 5.0, 15.0),
    ("hooks", "format", 1.0, 5.0),
    ("hooks", "size", 1.0, 5.0),
    ("duplicates", "duplicate", 1.0, 10.0),
    ("duplicates", "drift", 1.0, 10.0),
    ("tasks", "overdue", 0.5, 5.0),
];

pub struct Reading {
    pub read: usize,
    pub total: usize,
    pub unread: Vec<String>,
}

pub fn reading_list(sc: &Scope) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = start_files(sc).into_iter().map(|f| (f.path, f.full)).collect();
    for d in &sc.docs {
        if !out.iter().any(|(_, p)| real(p) == real(&d.path)) {
            out.push((display(sc, &d.path), d.path.clone()));
        }
    }
    out
}

pub fn reading(sc: &Scope, analysis: &Analysis) -> Reading {
    let plain = |s: &str| s.trim().replace('\\', "/").trim_start_matches("./").to_lowercase();
    let said: HashSet<String> = analysis.read.iter().map(|r| plain(r)).collect();
    let list = reading_list(sc);
    let total = list.len();
    let unread: Vec<String> = list.into_iter().filter(|(shown, full)| !said.contains(&plain(shown)) && !said.contains(&plain(&full.to_string_lossy()))).map(|(shown, _)| shown).collect();
    Reading { read: total - unread.len(), total, unread }
}

pub fn categories(findings: &[Finding]) -> Vec<Category> {
    let count = |kind: &str| findings.iter().filter(|f| f.kind == kind).count();
    let mut cats: Vec<Category> = Vec::new();
    for (cat, kind, per, cap) in KINDS.iter() {
        let n = count(kind);
        let pts = (n as f64 * per).min(*cap);
        match cats.iter_mut().find(|c| c.key == *cat) {
            Some(c) => {
                c.found += n;
                c.points += pts;
                c.max += cap;
            }
            None => cats.push(Category { key: cat, found: n, points: pts, max: *cap }),
        }
    }
    cats
}

fn imports(text: &str) -> Vec<String> {
    let re = Regex::new(r"(?:^|\s)@([~./A-Za-z0-9_\\-][^\s`]*\.[A-Za-z0-9]+)").unwrap();
    let mut out = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        for c in re.captures_iter(line) {
            out.push(c[1].to_string());
        }
    }
    out
}

pub fn start_files(sc: &Scope) -> Vec<StartFile> {
    let mut queue: Vec<(PathBuf, String, bool, usize, usize)> = Vec::new();
    for d in sc.docs.iter().filter(|d| d.start) {
        let lines = if d.group == crate::scope::Group::Memory { MEMORY_LINES } else { usize::MAX };
        queue.push((d.path.clone(), labels(&d.tools), d.imports, 0, lines));
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < queue.len() {
        let (p, tool, imp, depth, max) = queue[i].clone();
        i += 1;
        if !p.is_file() || !seen.insert(real(&p)) {
            continue;
        }
        let Ok(text) = read_text(&p) else { continue };
        let head: Vec<&str> = text.lines().take(max).collect();
        let chars = head.iter().map(|l| l.chars().count() + 1).sum::<usize>().saturating_sub(1);
        let chars = if max == MEMORY_LINES { chars.min(MEMORY_CHARS) } else { chars };
        out.push(StartFile { tool: tool.clone(), path: display(sc, &p), full: p.clone(), lines: head.len(), chars });
        if imp && depth < 5 {
            let base = p.parent().map(Path::to_path_buf).unwrap_or_default();
            for target in imports(&text) {
                let t = match target.strip_prefix("~/") {
                    Some(r) => sc.home.join(r),
                    None => base.join(&target),
                };
                queue.push((t, tool.clone(), true, depth + 1, usize::MAX));
            }
        }
    }
    out
}

pub struct Clean {
    pairs: Vec<(String, String)>,
    user: Option<Regex>,
    email: Regex,
    secret: Regex,
}

impl Clean {
    pub fn new(root: &Path, home: &Path) -> Clean {
        let mut pairs = Vec::new();
        let name = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
        for (p, rep) in [(root, name), (home, "~".to_string())] {
            let s = p.to_string_lossy().to_string();
            if s.len() > 3 {
                pairs.push((s.replace('/', "\\").to_lowercase(), rep.clone()));
                pairs.push((s.replace('\\', "/").to_lowercase(), rep));
            }
        }
        let user = home
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| n.chars().count() >= 3)
            .and_then(|n| Regex::new(&format!(r"(?i)\b{}\b", regex::escape(&n))).ok());
        Clean {
            pairs,
            user,
            email: Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap(),
            secret: Regex::new(r"[A-Za-z0-9_+-]{20,}").unwrap(),
        }
    }

    pub fn text(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (needle, rep) in &self.pairs {
            loop {
                let low = out.to_lowercase();
                let Some(at) = low.find(needle.as_str()) else { break };
                if low.len() != out.len() {
                    break;
                }
                out.replace_range(at..at + needle.len(), rep);
            }
        }
        out = self.email.replace_all(&out, "[email]").to_string();
        out = self
            .secret
            .replace_all(&out, |c: &regex::Captures| {
                let s = &c[0];
                let known = ["sk-", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "xoxb-", "xoxp-", "AKIA", "AIza"].iter().any(|p| s.starts_with(p));
                let mixed = s.len() >= 32 && s.chars().any(|c| c.is_ascii_digit()) && s.chars().any(|c| c.is_ascii_uppercase()) && s.chars().any(|c| c.is_ascii_lowercase());
                if known || mixed {
                    "[hidden]".to_string()
                } else {
                    s.to_string()
                }
            })
            .to_string();
        if let Some(u) = &self.user {
            out = u.replace_all(&out, "[user]").to_string();
        }
        out
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub struct Page<'a> {
    pub lang: &'a str,
    pub version: &'a str,
    pub project: String,
    pub today: String,
    pub score: i64,
    pub categories: Vec<Category>,
    pub findings: &'a [Finding],
    pub unclear: usize,
    pub old: &'a [Finding],
    pub reading: Reading,
    pub loaded: Option<Loaded>,
    pub ignored: usize,
    pub rule_files: usize,
    pub memory_files: usize,
    pub start: Vec<StartFile>,
    pub stats: Stats,
    pub analysis: &'a Analysis,
    pub analyzed: bool,
    pub tools: Vec<String>,
    pub not_checked: Vec<&'a str>,
}

const LABELS: &[(&str, &str, &str)] = &[
    ("title", "Context health report", "Context health 보고서"),
    ("theme", "Switch light or dark", "화면 밝기 바꾸기"),
    ("score", "Counted score", "프로그램이 센 점수"),
    ("read", "Read by the agent", "에이전트가 읽음"),
    ("read_line", "Read {n} of {t} files", "읽음 {n} / 전체 {t}"),
    ("read_part", "Rule problems were searched only in the files that were read. Not read:", "규칙 문제는 읽은 파일에서만 찾았습니다. 읽지 않은 파일:"),
    ("read_more", "and {n} more", "외 {n}개"),
    ("agent_title", "Found by reading (not in the score)", "읽어서 찾은 것 (점수에 넣지 않음)"),
    ("dup_rules", "Duplicated rules", "겹치는 규칙"),
    ("old_title", "Old records (not counted)", "옛 기록 (세지 않음)"),
    ("old_note", "These lines say that something was removed or moved, or are finished tasks, and the path does not exist.", "지웠거나 옮겼다고 적은 줄, 또는 끝난 할 일에 있는, 지금은 없는 경로입니다."),
    ("broken", "Findings", "찾은 문제"),
    ("rule_issues", "Rule issues", "규칙 문제"),
    ("start_chars", "Read at session start", "세션 시작 때 읽는 글"),
    ("chars", "characters", "자"),
    ("sessions", "Sessions analyzed", "분석한 세션"),
    ("details", "Details", "자세히"),
    ("t_scores", "Scores", "항목별 점수"),
    ("t_refs", "Findings", "찾은 문제"),
    ("t_rules", "Rules", "규칙"),
    ("t_usage", "How you use your agents", "에이전트 쓰는 방식"),
    ("t_improve", "What to improve", "개선할 점"),
    ("t_prompt", "Prompt to paste", "붙여넣을 프롬프트"),
    ("references", "References (links, @imports, paths)", "참조 (링크, @가져오기, 경로)"),
    ("hooks", "Hooks, settings and format", "훅·설정·형식"),
    ("duplicates", "Duplicates and differing copies", "중복과 어긋난 사본"),
    ("tasks", "Overdue tasks", "기한 지난 할 일"),
    ("contradictions", "Contradicting rules", "서로 어긋나는 규칙"),
    ("unnecessary", "Unneeded or outdated rules", "불필요하거나 낡은 규칙"),
    ("cat", "Item", "항목"),
    ("found", "Found", "찾은 수"),
    ("lost", "Points lost", "깎인 점수"),
    ("max", "Max", "최대"),
    ("item_score", "Score", "점수"),
    ("score_note", "Score = 100 minus the points lost. It only counts what the program found; it does not judge, and it does not include what the agent found by reading.", "점수 = 100 − 깎인 점수. 프로그램이 찾은 것의 수만 셉니다. 판단이 아니며, 에이전트가 읽어서 찾은 것은 들어 있지 않습니다."),
    ("load_title", "What a new Claude Code session holds at the start", "새 Claude Code 세션이 시작할 때 차지하는 양"),
    ("load_note", "Reported by Claude Code's own /context: {t}. Rows marked (deferred) are loaded only when needed and are not in this total.", "Claude Code의 /context가 알려 준 값입니다: {t}. (deferred) 줄은 필요할 때만 읽으며 이 합계에 들어 있지 않습니다."),
    ("load_skills", "Skills listed: {n}. Skills whose description was left out for lack of room: at least {c}.", "목록에 있는 스킬 {n}개. 자리가 모자라 설명이 빠진 스킬 적어도 {c}개."),
    ("load_unknown", "{u} more are shown with under 20 tokens, but their files were not found, so it is not known whether a description was left out.", "20토큰 미만으로 나온 스킬이 {u}개 더 있으나, 파일을 찾지 못해 설명이 빠졌는지 알 수 없습니다."),
    ("tokens", "Tokens", "토큰"),
    ("share", "Share", "비율"),
    ("start_title", "Files read at the start of every session", "세션마다 처음에 읽는 파일"),
    ("file", "File", "파일"),
    ("lines", "Lines", "줄"),
    ("kind", "Kind", "종류"),
    ("place", "Where", "자리"),
    ("what", "What is wrong", "무엇이 문제인가"),
    ("note", "Agent's note", "에이전트 의견"),
    ("tool", "Tool", "도구"),
    ("tools_line", "Tools checked", "점검한 도구"),
    ("k_drift", "Copies differ", "도구별 사본 어긋남"),
    ("no_refs", "The program found no problems.", "프로그램이 찾은 문제가 없습니다."),
    ("unclear", "paths could not be judged and are not counted.", "개의 경로는 판단할 수 없어 세지 않았습니다."),
    ("ignored", "findings are hidden by .context-health-ignore.", "건은 .context-health-ignore로 숨겼습니다."),
    ("k_contradiction", "Contradiction", "모순"),
    ("k_duplicate", "Duplicate", "중복"),
    ("k_unnecessary", "Unneeded", "불필요"),
    ("fix", "Suggested fix", "고치는 방법"),
    ("no_rules", "The agent found no contradicting, duplicated or unneeded rules.", "서로 어긋나거나 겹치거나 불필요한 규칙을 찾지 못했습니다."),
    ("not_analyzed", "The agent did not analyze this part.", "에이전트가 이 부분을 분석하지 않았습니다."),
    ("u_sessions", "Sessions", "세션"),
    ("u_messages", "Your messages", "보낸 메시지"),
    ("u_auto", "automatic messages left out", "건의 자동 알림은 뺐음"),
    ("u_tools", "Tool calls", "도구 호출"),
    ("u_interrupts", "Interrupts", "중간에 멈춤"),
    ("u_avg", "Average message length", "메시지 평균 길이"),
    ("u_top", "Most used tools", "많이 쓴 도구"),
    ("u_range", "Period", "기간"),
    ("no_sessions", "No recent sessions were found for this project.", "이 프로젝트의 최근 세션을 찾지 못했습니다."),
    ("u_by_tool", "Sessions by tool", "도구별 세션"),
    ("p_high", "High", "높음"),
    ("p_medium", "Medium", "보통"),
    ("p_low", "Low", "낮음"),
    ("no_improve", "No suggestions.", "제안이 없습니다."),
    ("prompt_help", "Copy this and paste it to your agent in this project. It asks the agent to make the fixes above, one at a time, with your OK.", "복사해서 이 프로젝트의 에이전트에게 붙여 넣으십시오. 위의 고칠 점을 하나씩, 허락을 받아 고치게 하는 글입니다."),
    ("copy", "Copy", "복사"),
    ("copied", "Copied", "복사함"),
    ("no_prompt", "No prompt was written.", "프롬프트가 없습니다."),
    ("footer", "Made by context-health {v}. The program only reads your files; this page is the only file it wrote. Paths under your home folder are shown as ~, and e-mail addresses and keys are hidden.", "context-health {v}로 만들었습니다. 프로그램은 파일을 읽기만 하고, 이 페이지 하나만 썼습니다. 사용자 폴더 경로는 ~로, 메일 주소와 키는 가려서 보입니다."),
    ("not_checked", "Not checked", "보지 않은 것"),
    ("checked_files", "{r} rule files, {m} memory files", "규칙 파일 {r}개, 기억 파일 {m}개"),
    ("default_summary", "Score {s}/100.", "점수 {s}/100."),
    ("no_start", "No files are read at session start.", "세션 시작 때 읽는 파일이 없습니다."),
];

fn t<'a>(lang: &str, key: &str) -> &'a str {
    LABELS.iter().find(|l| l.0 == key).map(|l| if lang == "ko" { l.2 } else { l.1 }).unwrap_or("")
}

const CSS: &str = r#":root{--background:oklch(0.99 0.002 90);--foreground:oklch(0.2 0.005 260);--card:oklch(1 0 0);--muted:oklch(0.965 0.003 90);--muted-foreground:oklch(0.5 0.008 260);--accent:oklch(0.955 0.004 90);--border:oklch(0.905 0.004 90);--primary:oklch(0.42 0.06 163.5);--primary-foreground:oklch(0.985 0.002 90);--primary-soft:oklch(0.42 0.06 163.5 / 0.1);--good:oklch(0.55 0.12 150);--warn:oklch(0.7 0.14 75);--bad:oklch(0.58 0.18 27);--radius:0.625rem;--shadow:0 1px 2px oklch(0 0 0 / 0.04),0 4px 16px oklch(0 0 0 / 0.04);--shadow-hover:0 2px 4px oklch(0 0 0 / 0.06),0 12px 32px oklch(0 0 0 / 0.08);--ease:cubic-bezier(0.22,1,0.36,1);--font-sans:"Pretendard Variable",Pretendard,"Apple SD Gothic Neo","Malgun Gothic",system-ui,sans-serif}
@media (prefers-color-scheme:dark){:root:not([data-theme="light"]){--background:oklch(0.15 0.004 260);--foreground:oklch(0.95 0.003 90);--card:oklch(0.19 0.004 260);--muted:oklch(0.22 0.004 260);--muted-foreground:oklch(0.68 0.006 260);--accent:oklch(0.26 0.004 260);--border:oklch(1 0 0 / 10%);--primary:oklch(0.74 0.08 160);--primary-foreground:oklch(0.15 0.004 260);--primary-soft:oklch(0.74 0.08 160 / 0.14);--shadow:none;--shadow-hover:0 8px 28px oklch(0 0 0 / 0.4)}}
:root[data-theme="dark"]{--background:oklch(0.15 0.004 260);--foreground:oklch(0.95 0.003 90);--card:oklch(0.19 0.004 260);--muted:oklch(0.22 0.004 260);--muted-foreground:oklch(0.68 0.006 260);--accent:oklch(0.26 0.004 260);--border:oklch(1 0 0 / 10%);--primary:oklch(0.74 0.08 160);--primary-foreground:oklch(0.15 0.004 260);--primary-soft:oklch(0.74 0.08 160 / 0.14);--shadow:none;--shadow-hover:0 8px 28px oklch(0 0 0 / 0.4)}
*{box-sizing:border-box}html{-webkit-text-size-adjust:100%}
body{margin:0;background:var(--background);color:var(--foreground);font-family:var(--font-sans);font-size:15px;line-height:1.6;letter-spacing:-0.01em;word-break:keep-all;overflow-wrap:anywhere;-webkit-font-smoothing:antialiased}
.wrap{max-width:1120px;margin:0 auto;padding:0 16px}@media (min-width:768px){.wrap{padding:0 32px}}
header{position:sticky;top:0;z-index:10;backdrop-filter:blur(12px);background:color-mix(in oklch,var(--background) 82%,transparent);border-bottom:1px solid var(--border)}
.bar{display:flex;align-items:center;gap:12px;height:56px}.brand{display:flex;align-items:center;gap:8px;font-weight:700}
.brand i{width:28px;height:28px;display:grid;place-items:center;border-radius:8px;background:var(--primary);color:var(--primary-foreground)}
.brand svg,.btn svg,.kpi .label svg{width:16px;height:16px}.spacer{flex:1}.meta{color:var(--muted-foreground);font-size:13px}
.btn{display:inline-flex;align-items:center;gap:6px;height:36px;padding:0 14px;border-radius:calc(var(--radius) - 2px);border:1px solid var(--border);background:var(--card);color:var(--foreground);font:inherit;font-size:14px;font-weight:500;cursor:pointer;transition:background .2s var(--ease),transform .15s var(--ease),border-color .2s}
.btn:hover{background:var(--accent)}.btn:active{transform:scale(0.97)}
.btn:focus-visible,.tab:focus-visible,th button:focus-visible{outline:2px solid var(--primary);outline-offset:2px}.btn.icon{width:36px;padding:0;justify-content:center}
main.wrap{padding-top:32px;padding-bottom:64px}@media (min-width:768px){main.wrap{padding-top:48px}}
h1{font-size:clamp(24px,4vw,32px);line-height:1.25;letter-spacing:-0.025em;margin:0 0 8px}
.lead{color:var(--muted-foreground);margin:0 0 28px;max-width:72ch}h2{font-size:18px;margin:40px 0 14px;letter-spacing:-0.015em}
h3{font-size:15px;margin:0 0 6px;letter-spacing:-0.01em}
.kpis{display:grid;gap:12px;grid-template-columns:repeat(auto-fit,minmax(min(100%,180px),1fr))}
.card{background:var(--card);border:1px solid var(--border);border-radius:var(--radius);box-shadow:var(--shadow);transition:transform .3s var(--ease),box-shadow .3s var(--ease)}
.card:hover{transform:translateY(-2px);box-shadow:var(--shadow-hover)}
.kpi{padding:18px 20px}.kpi .label{display:flex;align-items:center;gap:6px;color:var(--muted-foreground);font-size:13px}
.kpi .value{font-size:28px;font-weight:700;letter-spacing:-0.03em;margin-top:6px;font-variant-numeric:tabular-nums}.kpi .delta{font-size:13px;margin-top:2px;color:var(--muted-foreground)}
.good{color:var(--good)}.warn{color:var(--warn)}.bad{color:var(--bad)}
.tabs{position:relative;display:flex;gap:4px;border-bottom:1px solid var(--border);overflow-x:auto;scrollbar-width:none}
.tab{position:relative;padding:10px 14px;background:none;border:0;color:var(--muted-foreground);font:inherit;font-size:14px;font-weight:500;cursor:pointer;white-space:nowrap;transition:color .2s}
.tab[aria-selected="true"]{color:var(--foreground)}
.tab-ink{position:absolute;bottom:0;height:2px;background:var(--primary);border-radius:2px;transition:left .35s var(--ease),width .35s var(--ease)}
.panel{padding-top:16px;animation:rise .4s var(--ease)}.panel[hidden]{display:none}
.table-wrap{overflow-x:auto;border:1px solid var(--border);border-radius:var(--radius);background:var(--card)}
table{width:100%;border-collapse:collapse;font-size:14px}
th,td{padding:11px 14px;text-align:left;border-bottom:1px solid var(--border);white-space:nowrap;vertical-align:top}
td.text{white-space:normal;min-width:220px}
th{color:var(--muted-foreground);font-weight:500;font-size:13px;background:var(--muted)}
th button{all:unset;cursor:pointer;display:inline-flex;align-items:center;gap:4px}
tbody tr{transition:background .15s}tbody tr:hover{background:var(--accent)}tbody tr:last-child td{border-bottom:0}
td.num,th.num{text-align:right;font-variant-numeric:tabular-nums}
.badge{display:inline-block;padding:2px 8px;border-radius:999px;font-size:12px;font-weight:600;background:var(--primary-soft);color:var(--primary)}
.badge.bad{background:color-mix(in oklch,var(--bad) 12%,transparent);color:var(--bad)}.badge.warn{background:color-mix(in oklch,var(--warn) 16%,transparent);color:var(--warn)}
.chart{padding:20px}
.bar-row{display:grid;grid-template-columns:minmax(96px,240px) 1fr 44px;align-items:center;gap:10px;margin:10px 0;font-size:13px}
.bar-track{height:10px;background:var(--muted);border-radius:999px;overflow:hidden}
.bar-fill{height:100%;width:0;background:var(--primary);border-radius:999px;transition:width 1s var(--ease)}
.bar-fill.warn{background:var(--warn)}.bar-fill.bad{background:var(--bad)}
@media (max-width:560px){.bar-row{grid-template-columns:1fr 40px;row-gap:6px}.bar-row .bar-track{grid-column:1/-1;grid-row:2}}
.list{display:grid;gap:12px}.item{padding:16px 18px}.item p{margin:4px 0;color:var(--foreground)}
.item .sub{color:var(--muted-foreground);font-size:13px}.item .head{display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin-bottom:4px}
.note{color:var(--muted-foreground);font-size:13px;margin:12px 0 0}
code{font-family:ui-monospace,Consolas,"D2Coding",monospace;font-size:13px;background:var(--muted);padding:1px 5px;border-radius:4px}
pre.prompt{margin:0;padding:18px 20px;white-space:pre-wrap;font-family:ui-monospace,Consolas,"D2Coding",monospace;font-size:13.5px;line-height:1.6}
.prompt-bar{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-bottom:12px;flex-wrap:wrap}
.prompt-bar p{margin:0;color:var(--muted-foreground);font-size:14px;max-width:72ch}
footer{color:var(--muted-foreground);font-size:13px;border-top:1px solid var(--border);padding:20px 0 40px}
.reveal{opacity:0;transform:translateY(12px);transition:opacity .6s var(--ease),transform .6s var(--ease)}.reveal.in{opacity:1;transform:none}
@keyframes rise{from{opacity:0;transform:translateY(6px)}to{opacity:1;transform:none}}
@media print{.reveal{opacity:1;transform:none}header{position:static}.panel[hidden]{display:block}}
@media (prefers-reduced-motion:reduce){*,*::before,*::after{animation:none!important;transition:none!important}.reveal{opacity:1;transform:none}}"#;

const JS: &str = r#"const root=document.documentElement;
try{const t=localStorage.getItem('context-health-theme');if(t)root.dataset.theme=t}catch(e){}
document.getElementById('theme').onclick=()=>{const dark=root.dataset.theme?root.dataset.theme==='dark':matchMedia('(prefers-color-scheme: dark)').matches;root.dataset.theme=dark?'light':'dark';try{localStorage.setItem('context-health-theme',root.dataset.theme)}catch(e){}};
const still=matchMedia('(prefers-reduced-motion: reduce)').matches;
function countUp(el){if(still)return;const end=parseFloat(el.dataset.count),suf=el.dataset.suffix||'',t0=performance.now(),dur=900;const step=now=>{const p=Math.min(1,(now-t0)/dur),v=end*(1-Math.pow(1-p,3));el.textContent=Math.round(v).toLocaleString()+suf;if(p<1)requestAnimationFrame(step)};requestAnimationFrame(step)}
const growBars=scope=>scope.querySelectorAll('.bar-fill').forEach(b=>requestAnimationFrame(()=>b.style.width=b.dataset.w+'%'));
const io=new IntersectionObserver(es=>es.forEach(e=>{if(!e.isIntersecting)return;const el=e.target;el.classList.add('in');el.querySelectorAll('[data-count]').forEach(countUp);io.unobserve(el)}),{threshold:0.15});
document.querySelectorAll('.reveal').forEach(el=>{if(still)el.classList.add('in');else io.observe(el)});
const tabs=[...document.querySelectorAll('.tab')],ink=document.querySelector('.tab-ink');
const moveInk=t=>{ink.style.left=t.offsetLeft+'px';ink.style.width=t.offsetWidth+'px'};
tabs.forEach(t=>t.onclick=()=>{tabs.forEach(x=>{x.setAttribute('aria-selected',x===t);document.getElementById(x.getAttribute('aria-controls')).hidden=x!==t});moveInk(t);growBars(document.getElementById(t.getAttribute('aria-controls')))});
moveInk(tabs[0]);growBars(document.getElementById(tabs[0].getAttribute('aria-controls')));
addEventListener('resize',()=>moveInk(tabs.find(t=>t.getAttribute('aria-selected')==='true')));
document.querySelectorAll('table[data-sortable]').forEach(tb=>tb.querySelectorAll('th button').forEach((b,i)=>{let asc=true;b.onclick=()=>{const rows=[...tb.tBodies[0].rows];rows.sort((a,c)=>{const x=a.cells[i].innerText,y=c.cells[i].innerText,nx=parseFloat(x.replace(/,/g,'')),ny=parseFloat(y.replace(/,/g,''));const r=isNaN(nx)||isNaN(ny)?x.localeCompare(y):nx-ny;return asc?r:-r});rows.forEach(r=>tb.tBodies[0].appendChild(r));asc=!asc}}));
const cp=document.getElementById('copy');if(cp)cp.onclick=async()=>{const text=document.getElementById('prompt').innerText;try{await navigator.clipboard.writeText(text)}catch(e){const r=document.createRange();r.selectNodeContents(document.getElementById('prompt'));const s=getSelection();s.removeAllRanges();s.addRange(r);document.execCommand('copy');s.removeAllRanges()}const l=cp.querySelector('span');const old=l.textContent;l.textContent=cp.dataset.done;setTimeout(()=>l.textContent=old,1600)};"#;

const ICON_LEAF: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 20A7 7 0 0 1 9.8 6.1C15.5 5 17 4.48 19 2c1 2 2 4.18 2 8 0 5.5-4.78 10-10 10Z"/><path d="M2 21c0-3 1.85-5.36 5.08-6C9.5 14.52 12 13 13 12"/></svg>"#;
const ICON_THEME: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 3v18" /><path d="M12 3a9 9 0 0 1 0 18" fill="currentColor"/></svg>"#;
const ICON_COPY: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"#;

fn tone(score: i64) -> &'static str {
    if score >= 90 {
        "good"
    } else if score >= 70 {
        "warn"
    } else {
        "bad"
    }
}

fn message(lang: &str, f: &Finding) -> String {
    if lang != "ko" {
        return f.message.clone();
    }
    let t = f.target.as_str();
    match f.kind {
        "link" => format!("링크 대상 파일이 없습니다: {}", t),
        "import" => format!("@가져오기 대상 파일이 없습니다: {}", t.trim_start_matches('@')),
        "path" => format!("적힌 경로가 없습니다: {}", t),
        "hook" => format!("{} 훅이 없는 파일을 부릅니다: {}", f.message.split(' ').next().unwrap_or(""), t),
        "settings" => "설정 파일을 읽을 수 없거나 JSON이 아닙니다.".to_string(),
        "duplicate" if f.message.starts_with("same content") => format!("{}와 내용이 같습니다.", t),
        "duplicate" => format!("100자 넘는 줄 {}개가 {}에도 있습니다.", f.message.split(' ').next().unwrap_or(""), t),
        "overdue" => format!("기한 {}이 지난 할 일입니다.", t),
        "drift" => {
            let part = f.message.split("differs: ").nth(1).unwrap_or("");
            let x = part.split(" lines only here").next().unwrap_or("?");
            let y = part.split(", ").nth(1).and_then(|r| r.split(" only in ").next()).unwrap_or("?");
            format!("다른 도구용 같은 지침의 사본({})과 다릅니다. 이 파일에만 {}줄, 사본에만 {}줄.", t, x, y)
        }
        "format" => f.message.replace("Antigravity skips this rule: it has no frontmatter (--- trigger: ... ---)", "Antigravity가 이 규칙을 읽지 않습니다: 머리말(--- trigger: ... ---)이 없음").replace("Antigravity skips this rule: the frontmatter has no trigger", "Antigravity가 이 규칙을 읽지 않습니다: 머리말에 trigger가 없음").replace("Antigravity skips this rule: unknown trigger", "Antigravity가 이 규칙을 읽지 않습니다: 모르는 trigger"),
        "size" if t == "memory" => {
            let n: Vec<&str> = f.message.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).collect();
            format!("MEMORY.md가 커서 뒷부분이 잘립니다. ({}자, {}줄. Claude Code는 앞 {}줄 또는 약 {}자까지만 읽음)", n.first().unwrap_or(&"?"), n.get(1).unwrap_or(&"?"), MEMORY_LINES, MEMORY_CHARS)
        }
        "size" => format!("파일이 커서 {}가 뒷부분을 읽지 않습니다. ({})", if t == "codex" { "Codex" } else { "Antigravity" }, f.message.split(';').next().unwrap_or("")),
        _ => f.message.clone(),
    }
}

const NOT_CHECKED_KO: [&str; 7] = [
    "규칙끼리 뜻이 어긋나는지는 에이전트가 읽고 판단한 것이며 프로그램이 확인하지 않음",
    "훅이 바르게 도는지 (파일이 있는지만 봄)",
    "플러그인, 확장, MCP 서버, 기업 정책 파일",
    "Codex 기억, Gemini 개인 기억, Antigravity 지식 항목 (도구가 만든 상태 파일)",
    "Antigravity 앱과 IDE의 대화 (CLI 대화만 읽음)",
    "이름만 적힌(링크가 아닌) 경로가 지금 있어야 하는 것인지",
    "에이전트가 읽었다고 적은 파일을 실제로 읽었는지",
];

fn kind_name(lang: &str, kind: &str) -> String {
    match kind {
        "import" => "@import".into(),
        "link" | "path" | "hook" | "settings" | "duplicate" | "overdue" | "drift" | "format" | "size" => {
            let ko = [("link", "링크"), ("path", "경로"), ("hook", "훅"), ("settings", "설정"), ("duplicate", "중복"), ("overdue", "기한 지남"), ("drift", "사본 어긋남"), ("format", "형식"), ("size", "크기")];
            if lang == "ko" {
                ko.iter().find(|k| k.0 == kind).map(|k| k.1.to_string()).unwrap_or_default()
            } else {
                kind.into()
            }
        }
        k => k.into(),
    }
}

const TITLE_MAX: usize = 80;

fn title(summary: &str) -> (String, bool) {
    let flat = summary.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= TITLE_MAX {
        return (flat, false);
    }
    let cut: String = flat.chars().take(TITLE_MAX - 1).collect();
    let cut = cut.rfind(' ').filter(|i| cut[..*i].chars().count() > TITLE_MAX / 2).map(|i| cut[..i].to_string()).unwrap_or(cut);
    (format!("{}…", cut.replace('`', "").trim_end_matches([',', '.', ' '])), true)
}

pub fn html(p: &Page, clean: &Clean) -> String {
    let l = p.lang;
    let code = Regex::new(r"`([^`]+)`").unwrap();
    let txt = |s: &str| -> String { code.replace_all(&esc(&clean.text(s)), "<code>$1</code>").to_string() };
    let a = p.analysis;
    let mut h = String::new();
    let start_chars: usize = p.start.iter().map(|f| f.chars).sum();
    let summary = if a.summary.trim().is_empty() { t(l, "default_summary").replace("{s}", &p.score.to_string()) } else { a.summary.clone() };
    h.push_str(&format!("<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{} · {}</title>\n<style>\n{}\n</style>\n</head>\n<body>\n",
        if l == "ko" { "ko" } else { "en" }, esc(t(l, "title")), esc(&clean.text(&p.project)), CSS));
    h.push_str(&format!("<header><div class=\"wrap bar\"><div class=\"brand\"><i>{}</i><span>context-health</span></div><div class=\"spacer\"></div><span class=\"meta\">{}</span><button class=\"btn icon\" id=\"theme\" aria-label=\"{}\">{}</button></div></header>\n",
        ICON_LEAF, esc(&p.today), esc(t(l, "theme")), ICON_THEME));
    h.push_str("<main class=\"wrap\">\n");
    let (heading, shortened) = title(&clean.text(&summary));
    let read_line = t(l, "read_line").replace("{n}", &p.reading.read.to_string()).replace("{t}", &p.reading.total.to_string());
    h.push_str(&format!("<p class=\"read-line reveal\"><span class=\"badge {}\">{}</span></p>\n", if p.reading.unread.is_empty() { "" } else { "warn" }, esc(&read_line)));
    h.push_str(&format!("<h1 class=\"reveal\">{}</h1>\n", txt(&heading)));
    if shortened {
        h.push_str(&format!("<p class=\"reveal\">{}</p>\n", txt(&summary)));
    }
    h.push_str(&format!("<p class=\"lead reveal\">{} · {} · {} · {}: {}</p>\n",
        esc(&clean.text(&p.project)), esc(&p.today), esc(&t(l, "checked_files").replace("{r}", &p.rule_files.to_string()).replace("{m}", &p.memory_files.to_string())), esc(t(l, "tools_line")), esc(&p.tools.join(", "))));
    if !p.reading.unread.is_empty() {
        let names: Vec<String> = p.reading.unread.iter().take(20).map(|x| format!("<code>{}</code>", esc(&clean.text(x)))).collect();
        let more = p.reading.unread.len().saturating_sub(20);
        let more = if more > 0 { format!(" {}", esc(&t(l, "read_more").replace("{n}", &more.to_string()))) } else { String::new() };
        h.push_str(&format!("<p class=\"note reveal\" style=\"margin:0 0 28px\">{} {}{}</p>\n", esc(t(l, "read_part")), names.join(", "), more));
    }
    let many = p.tools.len() > 1;
    let tool_th = if many { format!("<th><button>{}</button></th>", esc(t(l, "tool"))) } else { String::new() };
    let tool_td = |v: &str| if many { format!("<td>{}</td>", esc(v)) } else { String::new() };
    let rule_issues = a.rules.len();
    let kpi = |label: &str, value: String, count: Option<String>, delta: &str, cls: &str| -> String {
        let data = count.map(|c| format!(" data-count=\"{}\"", c)).unwrap_or_default();
        format!("<div class=\"card kpi reveal\"><div class=\"label\">{}</div><div class=\"value {}\"{}>{}</div><div class=\"delta\">{}</div></div>\n", esc(label), cls, data, value, delta)
    };
    h.push_str("<section class=\"kpis\">\n");
    h.push_str(&kpi(t(l, "score"), p.score.to_string(), Some(p.score.to_string()), "/ 100", tone(p.score)));
    h.push_str(&kpi(t(l, "broken"), p.findings.len().to_string(), Some(p.findings.len().to_string()), "", if p.findings.is_empty() { "good" } else { "warn" }));
    h.push_str(&kpi(t(l, "rule_issues"), if p.analyzed { rule_issues.to_string() } else { "-".into() }, p.analyzed.then(|| rule_issues.to_string()), "", if !p.analyzed || rule_issues == 0 { "" } else { "warn" }));
    h.push_str(&kpi(t(l, "start_chars"), start_chars.to_string(), Some(start_chars.to_string()), &esc(t(l, "chars")), ""));
    h.push_str(&kpi(t(l, "sessions"), p.stats.sessions.to_string(), Some(p.stats.sessions.to_string()), "", ""));
    h.push_str("</section>\n");

    let tabs = [("p1", "t_scores"), ("p2", "t_refs"), ("p3", "t_rules"), ("p4", "t_usage"), ("p5", "t_improve"), ("p6", "t_prompt")];
    h.push_str(&format!("<h2 class=\"reveal\">{}</h2>\n<div class=\"tabs\" role=\"tablist\">\n", esc(t(l, "details"))));
    for (i, (id, key)) in tabs.iter().enumerate() {
        h.push_str(&format!("<button class=\"tab\" role=\"tab\" aria-selected=\"{}\" aria-controls=\"{}\">{}</button>\n", i == 0, id, esc(t(l, key))));
    }
    h.push_str("<span class=\"tab-ink\"></span>\n</div>\n");

    h.push_str("<div class=\"panel\" id=\"p1\" role=\"tabpanel\">\n<div class=\"card chart\">\n");
    for c in &p.categories {
        let s = c.score();
        h.push_str(&format!("<div class=\"bar-row\"><span>{}</span><div class=\"bar-track\"><div class=\"bar-fill {}\" data-w=\"{}\"></div></div><span class=\"num\">{}</span></div>\n", esc(t(l, c.key)), tone(s), s.max(0), s));
    }
    h.push_str("</div>\n<div class=\"table-wrap\" style=\"margin-top:12px\"><table data-sortable><thead><tr>");
    for (k, num) in [("cat", false), ("found", true), ("lost", true), ("max", true), ("item_score", true)] {
        h.push_str(&format!("<th{}><button>{}</button></th>", if num { " class=\"num\"" } else { "" }, esc(t(l, k))));
    }
    h.push_str("</tr></thead><tbody>\n");
    for c in &p.categories {
        h.push_str(&format!("<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>\n",
            esc(t(l, c.key)), c.found, c.points, c.max, c.score()));
    }
    h.push_str(&format!("</tbody></table></div>\n<p class=\"note\">{}</p>\n", esc(t(l, "score_note"))));
    h.push_str(&format!("<h2>{}</h2>\n<p class=\"note\" style=\"margin:0 0 12px\">{}</p>\n<div class=\"table-wrap\"><table><thead><tr><th>{}</th><th class=\"num\">{}</th></tr></thead><tbody>\n", esc(t(l, "agent_title")), esc(&read_line), esc(t(l, "cat")), esc(t(l, "found"))));
    for (kind, label) in [("contradiction", "contradictions"), ("duplicate", "dup_rules"), ("unnecessary", "unnecessary")] {
        let n = a.rules.iter().filter(|r| r.kind == kind).count();
        h.push_str(&format!("<tr><td>{}</td><td class=\"num\">{}</td></tr>\n", esc(t(l, label)), if p.analyzed { n.to_string() } else { "-".into() }));
    }
    h.push_str("</tbody></table></div>\n");
    if let Some(x) = &p.loaded {
        h.push_str(&format!("<h2>{}</h2>\n<p class=\"note\" style=\"margin:0 0 12px\">{}</p>\n<div class=\"table-wrap\"><table><thead><tr><th>{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th></tr></thead><tbody>\n", esc(t(l, "load_title")), esc(&t(l, "load_note").replace("{t}", &x.total)), esc(t(l, "cat")), esc(t(l, "tokens")), esc(t(l, "share"))));
        for c in &x.categories {
            h.push_str(&format!("<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>\n", esc(&c.name), esc(&c.tokens), esc(&c.percent)));
        }
        let mut skills = t(l, "load_skills").replace("{n}", &x.skills.to_string()).replace("{c}", &x.skills_without_text.to_string());
        if x.skills_unknown > 0 {
            skills.push_str(&format!(" {}", t(l, "load_unknown").replace("{u}", &x.skills_unknown.to_string())));
        }
        h.push_str(&format!("</tbody></table></div>\n<p class=\"note\">{}</p>\n", esc(&skills)));
    }
    h.push_str(&format!("<h2>{}</h2>\n", esc(t(l, "start_title"))));
    if p.start.is_empty() {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "no_start"))));
    } else {
        h.push_str(&format!("<div class=\"table-wrap\"><table data-sortable><thead><tr>{}<th><button>{}</button></th><th class=\"num\"><button>{}</button></th><th class=\"num\"><button>{}</button></th></tr></thead><tbody>\n", tool_th, esc(t(l, "file")), esc(t(l, "lines")), esc(t(l, "chars"))));
        for f in &p.start {
            h.push_str(&format!("<tr>{}<td><code>{}</code></td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>\n", tool_td(&f.tool), esc(&clean.text(&f.path)), f.lines, f.chars));
        }
        h.push_str("</tbody></table></div>\n");
    }
    h.push_str("</div>\n");

    h.push_str("<div class=\"panel\" id=\"p2\" role=\"tabpanel\" hidden>\n");
    if p.findings.is_empty() {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "no_refs"))));
    } else {
        h.push_str(&format!("<div class=\"table-wrap\"><table data-sortable><thead><tr>{}<th><button>{}</button></th><th><button>{}</button></th><th><button>{}</button></th><th><button>{}</button></th></tr></thead><tbody>\n",
            tool_th, esc(t(l, "kind")), esc(t(l, "place")), esc(t(l, "what")), esc(t(l, "note"))));
        for f in p.findings {
            let at = if f.line > 0 { format!("{}:{}", f.file, f.line) } else { f.file.clone() };
            let note = a.finding_notes.get(&f.key()).map(|n| txt(n)).unwrap_or_default();
            h.push_str(&format!("<tr>{}<td><span class=\"badge warn\">{}</span></td><td><code>{}</code></td><td class=\"text\">{}</td><td class=\"text\">{}</td></tr>\n",
                tool_td(&f.tool), esc(&kind_name(l, f.kind)), esc(&clean.text(&at)), esc(&clean.text(&message(l, f))), note));
        }
        h.push_str("</tbody></table></div>\n");
    }
    if !p.old.is_empty() {
        h.push_str(&format!("<h2>{}</h2>\n<p class=\"note\" style=\"margin:0 0 12px\">{}</p>\n<div class=\"table-wrap\"><table data-sortable><thead><tr><th><button>{}</button></th><th><button>{}</button></th></tr></thead><tbody>\n", esc(t(l, "old_title")), esc(t(l, "old_note")), esc(t(l, "place")), esc(t(l, "what"))));
        for f in p.old {
            h.push_str(&format!("<tr><td><code>{}</code></td><td class=\"text\">{}</td></tr>\n", esc(&clean.text(&format!("{}:{}", f.file, f.line))), esc(&clean.text(&message(l, f)))));
        }
        h.push_str("</tbody></table></div>\n");
    }
    if p.unclear > 0 {
        h.push_str(&format!("<p class=\"note\">{} {}</p>\n", p.unclear, esc(t(l, "unclear"))));
    }
    if p.ignored > 0 {
        h.push_str(&format!("<p class=\"note\">{} {}</p>\n", p.ignored, esc(t(l, "ignored"))));
    }
    h.push_str("</div>\n");

    h.push_str("<div class=\"panel\" id=\"p3\" role=\"tabpanel\" hidden>\n");
    if !p.analyzed {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "not_analyzed"))));
    } else if a.rules.is_empty() {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "no_rules"))));
    } else {
        h.push_str("<div class=\"list\">\n");
        for r in &a.rules {
            let (label, cls) = match r.kind.as_str() {
                "contradiction" => (t(l, "k_contradiction"), "bad"),
                "duplicate" => (t(l, "k_duplicate"), "warn"),
                _ => (t(l, "k_unnecessary"), ""),
            };
            let places: Vec<String> = r.places.iter().map(|x| format!("<code>{}</code>", esc(&clean.text(x)))).collect();
            h.push_str(&format!("<div class=\"card item\"><div class=\"head\"><span class=\"badge {}\">{}</span><h3>{}</h3></div><p class=\"sub\">{}</p><p>{}</p>", cls, esc(label), txt(&r.title), places.join(" · "), txt(&r.detail)));
            if !r.fix.trim().is_empty() {
                h.push_str(&format!("<p class=\"sub\">{}: {}</p>", esc(t(l, "fix")), txt(&r.fix)));
            }
            h.push_str("</div>\n");
        }
        h.push_str("</div>\n");
    }
    h.push_str("</div>\n");

    h.push_str("<div class=\"panel\" id=\"p4\" role=\"tabpanel\" hidden>\n");
    let st = &p.stats;
    if st.sessions == 0 {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "no_sessions"))));
    } else {
        h.push_str("<section class=\"kpis\">\n");
        h.push_str(&kpi(t(l, "u_sessions"), st.sessions.to_string(), None, &esc(&format!("{} {} ~ {}", t(l, "u_range"), st.first_day, st.last_day)), ""));
        h.push_str(&kpi(t(l, "u_messages"), st.messages.to_string(), None, &if st.automatic > 0 { esc(&format!("{} {}", st.automatic, t(l, "u_auto"))) } else { String::new() }, ""));
        h.push_str(&kpi(t(l, "u_tools"), st.tool_calls.to_string(), None, "", ""));
        h.push_str(&kpi(t(l, "u_interrupts"), st.interrupts.to_string(), None, "", ""));
        h.push_str(&kpi(t(l, "u_avg"), st.average_message_chars.to_string(), None, &esc(t(l, "chars")), ""));
        h.push_str("</section>\n");
        if st.by_tool.len() > 1 {
            let max = st.by_tool.iter().map(|x| x.1).max().unwrap_or(1).max(1);
            h.push_str(&format!("<h2>{}</h2>\n<div class=\"card chart\">\n", esc(t(l, "u_by_tool"))));
            for (name, n) in &st.by_tool {
                h.push_str(&format!("<div class=\"bar-row\"><span>{}</span><div class=\"bar-track\"><div class=\"bar-fill\" data-w=\"{}\"></div></div><span class=\"num\">{}</span></div>\n", esc(name), n * 100 / max, n));
            }
            h.push_str("</div>\n");
        }
        if let Some(max) = st.top_tools.first().map(|x| x.1) {
            h.push_str(&format!("<h2>{}</h2>\n<div class=\"card chart\">\n", esc(t(l, "u_top"))));
            for (name, n) in &st.top_tools {
                h.push_str(&format!("<div class=\"bar-row\"><span><code>{}</code></span><div class=\"bar-track\"><div class=\"bar-fill\" data-w=\"{}\"></div></div><span class=\"num\">{}</span></div>\n", esc(name), n * 100 / max.max(1), n));
            }
            h.push_str("</div>\n");
        }
    }
    if !p.analyzed {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "not_analyzed"))));
    } else {
        if !a.usage.summary.trim().is_empty() {
            h.push_str(&format!("<p style=\"margin-top:20px;max-width:80ch\">{}</p>\n", txt(&a.usage.summary)));
        }
        h.push_str("<div class=\"list\">\n");
        for pt in &a.usage.points {
            h.push_str(&format!("<div class=\"card item\"><h3>{}</h3><p>{}</p></div>\n", txt(&pt.title), txt(&pt.detail)));
        }
        h.push_str("</div>\n");
    }
    h.push_str("</div>\n");

    h.push_str("<div class=\"panel\" id=\"p5\" role=\"tabpanel\" hidden>\n");
    if !p.analyzed {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "not_analyzed"))));
    } else if a.improvements.is_empty() {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, "no_improve"))));
    } else {
        h.push_str("<div class=\"list\">\n");
        for (i, m) in a.improvements.iter().enumerate() {
            let (key, cls) = match m.priority.as_str() {
                "high" => ("p_high", "bad"),
                "low" => ("p_low", ""),
                _ => ("p_medium", "warn"),
            };
            h.push_str(&format!("<div class=\"card item\"><div class=\"head\"><span class=\"badge {}\">{}</span><h3>{}. {}</h3></div><p>{}</p></div>\n", cls, esc(t(l, key)), i + 1, txt(&m.title), txt(&m.detail)));
        }
        h.push_str("</div>\n");
    }
    h.push_str("</div>\n");

    h.push_str("<div class=\"panel\" id=\"p6\" role=\"tabpanel\" hidden>\n");
    if a.prompt.trim().is_empty() {
        h.push_str(&format!("<p class=\"note\">{}</p>\n", esc(t(l, if p.analyzed { "no_prompt" } else { "not_analyzed" }))));
    } else {
        h.push_str(&format!("<div class=\"prompt-bar\"><p>{}</p><button class=\"btn\" id=\"copy\" data-done=\"{}\">{}<span>{}</span></button></div>\n<div class=\"card\"><pre class=\"prompt\" id=\"prompt\">{}</pre></div>\n",
            esc(t(l, "prompt_help")), esc(t(l, "copied")), ICON_COPY, esc(t(l, "copy")), esc(&clean.text(a.prompt.trim()))));
    }
    h.push_str("</div>\n</main>\n");
    h.push_str(&format!("<footer><div class=\"wrap\"><p>{}</p><p>{}: {}.</p></div></footer>\n",
        esc(&t(l, "footer").replace("{v}", p.version)), esc(t(l, "not_checked")), esc(&if l == "ko" { NOT_CHECKED_KO.join("; ") } else { p.not_checked.join("; ") })));
    h.push_str(&format!("<script>\n{}\n</script>\n</body>\n</html>\n", JS));
    h
}
