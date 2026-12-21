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
    pub old: bool,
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

const PARTICLES: [&str; 37] = [
    "에서는", "에서도", "으로는", "까지는", "이라는", "이었다", "입니다", "에서", "에는", "에도", "에만", "으로", "로는", "까지", "부터", "처럼", "보다", "마다", "라는", "였다", "이다", "이며", "이고", "이나", "에", "의", "은", "는", "이", "가", "을", "를", "로", "와", "과", "도", "만",
];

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

fn gone_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)\b(removed|deleted|renamed|moved|deprecated|legacy|formerly|no longer|used to|replaced|obsolete|archived)\b|옛|지웠|지운|삭제|옮겼|옮긴|없어졌|없앴|폐기|대체됨|대체했|이관")
}

fn not_gone_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)\b(?:is|are|was|were|be|been|being)\s+used to\b|\b(?:not|never)\s+(?:be\s+)?(?:removed|deleted|renamed|moved)\b|삭제하지|삭제 금지")
}

fn later_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)\b(written|writes to|creates|created|generates|generated|saved to|saves to)\b|쓰고|쓴다|만든다|만들고|만들어|생성|저장")
}

fn block_start_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^\s*(?:[-*+]\s|\d+[.)]\s|#|\||>)")
}

fn placeholder_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)[*?<>{}\[\]$%|]|yyyy|nnnn|(?-i:\bNNN\b)|mm-dd|\.\.\.|…|xxx")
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

fn abs_start_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?:^|[^A-Za-z0-9/\\~])((?:[A-Za-z]:|~)[\\/])")
}

fn ext_end_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, &format!(r"(?i)^[^\s]*?\.(?:{})(?:[^A-Za-z0-9_.\-/\\]|$)", EXT))
}

fn particle_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, &format!(r"^(?:{})(?:[^\p{{L}}\p{{N}}_]|$)", PARTICLES.join("|")))
}

fn line_suffix_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r":\d+(?::\d+)?$|#[^/\\]*$")
}

fn checkbox_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^\s*(?:[-*+]|\d+[.)])\s+\[ \]\s")
}

fn finished_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^\s*(?:[-*+]|\d+[.)])\s+\[[xX]\]\s")
}

fn already_done_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^\s*(?:(?:받은|들어온|나온|온|쓴|모은|만든|보낸|낸|읽은|본|찾은|한|된|(?:정리|반영|처리|기록|입력|확인|작성|등록|접수|제출|발생|수집|집계|저장|확정|완료)(?:한|된))\s|(?:[^\s,;.]+\s+){0,2}(?:반영|[^\s,;.]*(?:함|했음|했다|하였음|하였다|됨|됐음|됐다|되었음|되었다|받음|받았음|받았다|넣음|넣었음|넣었다|마침|마쳤음|마쳤다|끝냄|끝냈음|끝냈다|보냄|보냈음|보냈다))(?:[^\p{L}\p{N}_]|$))")
}

fn still_to_do_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"^\s*(?:[^\s,;.]+\s+){0,2}[^\s,;.]*(?:야\s*(?:함|됨)|필요함|요함)")
}

fn still_due(whole: &str, rest: &str) -> bool {
    !whole.ends_with("까지") || !already_done_re().is_match(rest) || still_to_do_re().is_match(rest)
}

fn deadline_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i)(?:\b(?:due|deadline|by|until|before)\b|\x{1F4C5}|\x{23F3}|까지|마감|기한)\s*:{0,2}\s*(20\d\d)-(\d\d)-(\d\d)\b|\b(20\d\d)-(\d\d)-(\d\d)\s*(?:까지|마감|기한)")
}

fn short_deadline_re() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?:^|[^\d/.])(?:(20\d\d)[/.년]\s*)?(?:(\d{1,2})/(\d{1,2})|(\d{1,2})월\s*(\d{1,2})일)(?:\s*\([월화수목금토일]\))?(?:\s*\d{1,2}(?::\d\d|시))?\s*(?:까지|마감|기한)|(?:마감|기한)(?:일|은|:|\s)*(?:(20\d\d)[/.년]\s*)?(?:(\d{1,2})/(\d{1,2})|(\d{1,2})월\s*(\d{1,2})일)")
}

pub fn display(scope: &Scope, p: &Path) -> String {
    if let Ok(r) = p.strip_prefix(&scope.root) {
        return slash(r);
    }
    for (up, dir) in scope.root.ancestors().enumerate().skip(1).take_while(|(_, d)| d.parent().is_some() && !crate::scope::same(d, &scope.home)) {
        if scope.parents.iter().any(|x| x == p) {
            if let Ok(r) = p.strip_prefix(dir) {
                return format!("{}{}", "../".repeat(up), slash(r));
            }
        }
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
            Verdict::Missing(anchored(scope, p))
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
    if t.chars().any(char::is_whitespace) {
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
    Finding { kind, file: display(scope, &doc.path), line, target: target.to_string(), message, counted, old: false, tool: labels(&doc.tools) }
}

enum Abs {
    Found,
    Missing(String),
}

#[derive(Default)]
struct Dirs {
    names: HashMap<PathBuf, Vec<String>>,
}

impl Dirs {
    fn entries(&mut self, dir: &Path) -> &[String] {
        self.names.entry(dir.to_path_buf()).or_insert_with(|| {
            let mut v: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
            v.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
            v
        })
    }
}

fn starts_with_name<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    for n in name.chars() {
        let c = rest.next()?;
        if c != n && !c.to_lowercase().eq(n.to_lowercase()) {
            return None;
        }
    }
    Some(rest.as_str())
}

fn name_ends(rest: &str, code: bool) -> bool {
    match rest.chars().next() {
        None => true,
        Some('.') => !rest[1..].starts_with(|c: char| c.is_alphanumeric()),
        Some(c) if matches!(c, '_' | '-' | '$' | '%' | '*' | '<' | '{' | '[') => false,
        Some(c) if c.is_alphanumeric() => !code && particle_re().is_match(rest),
        Some(_) => true,
    }
}

fn nothing_follows(rest: &str, code: bool) -> bool {
    match rest.chars().next() {
        None => true,
        Some(c) => c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ',' | ';' | '」' | '』' | '”' | '’') || !code && particle_re().is_match(rest),
    }
}

fn without_particle<'a>(token: &'a str, particle: &str) -> Option<&'a str> {
    let left = token.strip_suffix(particle)?;
    let name = left.rsplit(['/', '\\']).next().unwrap_or("");
    let last = name.chars().last()?;
    let closed = ('가'..='힣').contains(&last) && (last as u32 - '가' as u32) % 28 != 0;
    let fits = match particle {
        "은" | "이" | "을" | "과" => closed || last.is_ascii(),
        "는" | "가" | "를" | "와" => !closed,
        _ => true,
    };
    (fits && name.chars().count() >= 2).then_some(left)
}

fn missing_end(rest: &str, code: bool) -> usize {
    let hard = rest.find(['"', '<', '>', '|', '*', '?', ':', '`', '\n']).unwrap_or(rest.len());
    let rest = &rest[..hard];
    if let Some(m) = ext_end_re().find(rest) {
        let whole = m.as_str();
        return whole.char_indices().last().filter(|(_, c)| !c.is_ascii_alphanumeric()).map(|(i, _)| i).unwrap_or(whole.len());
    }
    if code {
        let next = abs_start_re().captures(rest).and_then(|c| c.get(1)).map(|m| m.start()).unwrap_or(rest.len());
        let flag = rest.find(" -").unwrap_or(rest.len());
        let cut = &rest[..next.min(flag)];
        let named = cut.match_indices(char::is_whitespace).map(|(i, _)| i).find(|i| ext_re().is_match(&cut[..*i]));
        return named.unwrap_or(cut.trim_end().len());
    }
    let end = rest.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '\'' | '」' | '』' | '”' | '’' | '·' | '→' | '、')).unwrap_or(rest.len());
    let token = &rest[..end];
    PARTICLES.iter().find_map(|p| without_particle(token, p)).map(str::len).unwrap_or(end)
}

fn on_disk(dir: &Path, rest: &str, code: bool) -> Option<(String, usize)> {
    let to_sep = rest.find(['/', '\\']).unwrap_or(rest.len());
    let part = &rest[..to_sep];
    let word = part.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ')' | '"' | '\'')).unwrap_or(part.len());
    [part.len(), word, missing_end(part, code)].into_iter().find(|n| {
        let name = &part[..*n];
        !name.trim().is_empty() && !name.contains([':', '*', '?']) && !name.ends_with(['.', ' ']) && dir.join(name).exists()
    }).map(|n| (part[..n].to_string(), n))
}

fn walk_absolute(scope: &Scope, dirs: &mut Dirs, text: &str, code: bool) -> (Option<Abs>, usize) {
    let seps = ['/', '\\'];
    let head = text.find(seps).map(|i| i + 1).unwrap_or(text.len());
    let mut dir = if text.starts_with('~') { scope.home.clone() } else { PathBuf::from(&text[..head]) };
    let mut at = head;
    loop {
        at += text[at..].len() - text[at..].trim_start_matches(seps).len();
        let rest = &text[at..];
        if let Some(up) = [("..", true), (".", false)].iter().find(|(d, _)| rest.strip_prefix(d).map(|r| r.starts_with(seps)).unwrap_or(false)) {
            if up.1 {
                dir.pop();
            }
            at += up.0.len();
            continue;
        }
        if nothing_follows(rest, code) {
            return (Some(Abs::Found), at);
        }
        let mut next = None;
        for name in dirs.entries(&dir) {
            if let Some(tail) = starts_with_name(rest, name) {
                if tail.starts_with(seps) || name_ends(tail, code) {
                    next = Some((name.clone(), rest.len() - tail.len()));
                    break;
                }
            }
        }
        let next = next.or_else(|| on_disk(&dir, rest, code));
        match next {
            Some((name, len)) => {
                dir.push(name);
                at += len;
                if !text[at..].starts_with(seps) {
                    return (Some(Abs::Found), at);
                }
            }
            None => {
                let end = at + missing_end(rest, code);
                let stop = text[end..].chars().next();
                let target = clean_ref(&text[..end]);
                if matches!(stop, Some('<' | '*' | '?' | '|')) || placeholder_re().is_match(&target) {
                    return (None, end.max(at));
                }
                if exists(Path::new(&expand(scope, &target))) {
                    return (Some(Abs::Found), end);
                }
                return (Some(Abs::Missing(target)), end);
            }
        }
    }
}

fn missing_absolutes(scope: &Scope, dirs: &mut Dirs, text: &str, code: bool, skip_at: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(m) = abs_start_re().captures_at(text, from).and_then(|c| c.get(1)) {
        let imported = skip_at && text[..m.start()].ends_with('@');
        let whole = code && m.start() == 0 && exists(Path::new(&expand(scope, text)));
        let (found, used) = if whole { (Some(Abs::Found), text.len()) } else { walk_absolute(scope, dirs, &text[m.start()..], code) };
        if let (Some(Abs::Missing(t)), false) = (found, imported) {
            out.push(t);
        }
        from = (m.start() + used).max(m.end());
    }
    out
}

fn starts_absolute(t: &str) -> bool {
    drive_re().is_match(t) || t.starts_with("~/") || t.starts_with("~\\")
}

fn says_gone(line: &str) -> bool {
    gone_re().is_match(&not_gone_re().replace_all(line, " "))
}

struct Refs<'a> {
    scope: &'a Scope,
    doc: &'a Doc,
    at: HashMap<(&'static str, String), usize>,
    out: Vec<Finding>,
}

impl Refs<'_> {
    fn add(&mut self, kind: &'static str, line: usize, target: &str, message: String, counted: bool, old: bool) {
        let mut f = finding(self.scope, self.doc, kind, line, target, message, counted && !old);
        f.old = old;
        let key = (kind, target.replace('\\', "/").trim_end_matches('/').to_lowercase());
        let rank = |f: &Finding| (f.counted, !f.old);
        match self.at.get(&key) {
            Some(i) if rank(&self.out[*i]) >= rank(&f) => {}
            Some(i) => self.out[*i] = f,
            None => {
                self.at.insert(key, self.out.len());
                self.out.push(f);
            }
        }
    }
}

pub fn references(scope: &Scope) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut dirs = Dirs::default();
    for doc in &scope.docs {
        let dir = doc.path.parent().map(Path::to_path_buf).unwrap_or_else(|| scope.root.clone());
        let mut refs = Refs { scope, doc, at: HashMap::new(), out: Vec::new() };
        let lines = scan::all_lines(&doc.text);
        for (i, line) in lines.iter().enumerate() {
            let named = |t: &str| {
                let what = if t.ends_with(['/', '\\']) { "folder" } else if ext_re().is_match(t) { "file" } else { "folder or file" };
                format!("{} named in the text does not exist: {}", what, t)
            };
            if line.block {
                for t in missing_absolutes(scope, &mut dirs, &line.raw, true, false) {
                    refs.add("path", line.no, &t, named(&t), false, false);
                }
                continue;
            }
            let before = i
                .checked_sub(1)
                .map(|j| &lines[j])
                .filter(|p| !p.block && p.no + 1 == line.no && !p.raw.trim().is_empty() && !p.raw.trim_end().ends_with(['.', '!', '?', ':', '|']) && !block_start_re().is_match(&line.raw));
            let past = |l: &scan::Line| says_gone(&l.plain) || finished_re().is_match(&l.raw);
            let old = past(line) || before.map(past).unwrap_or(false);
            let later = later_re().is_match(&line.plain) || before.map(|p| later_re().is_match(&p.plain)).unwrap_or(false);
            let mut plain = line.plain.clone();
            for c in link_re().captures_iter(&line.plain) {
                if let Some(m) = c.get(1) {
                    plain.replace_range(m.range(), &" ".repeat(m.len()));
                }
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
                if !exists(&p) {
                    refs.add("link", line.no, &t, format!("markdown link points to a missing file: {}", t), counted, old);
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
                    if !exists(&p) {
                        refs.add("import", line.no, &format!("@{}", t), format!("@import points to a missing file: {}", t), true, false);
                    }
                }
            }
            let mut absolute = missing_absolutes(scope, &mut dirs, &plain, false, doc.imports);
            for s in &line.spans {
                absolute.extend(missing_absolutes(scope, &mut dirs, s, true, false));
                let t = clean_ref(s);
                if starts_absolute(&t) || !path_like(&t) || later && !old {
                    continue;
                }
                if let Verdict::Missing(counted) = judge(scope, doc, &t) {
                    if counted || !old {
                        refs.add("path", line.no, &t, named(&t), counted, old);
                    }
                }
            }
            for t in absolute {
                let counted = anchored(scope, Path::new(&expand(scope, &t)));
                refs.add("path", line.no, &t, named(&t), counted, old);
            }
        }
        out.append(&mut refs.out);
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

const YEAR_TURN_DAYS: i64 = 270;

pub type Day = (i32, u32, u32);

fn day_number(d: Day) -> i64 {
    let (y, m, day) = (d.0 as i64 - (d.1 <= 2) as i64, d.1 as i64, d.2 as i64);
    365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + day
}

fn likely_year(month: u32, day: u32, today: Day) -> Day {
    let away = day_number((today.0, month, day)) - day_number(today);
    let year = if away < -YEAR_TURN_DAYS {
        today.0 + 1
    } else if away > YEAR_TURN_DAYS {
        today.0 - 1
    } else {
        today.0
    };
    (year, month, day)
}

fn deadlines(text: &str, today: Day) -> Vec<Day> {
    let mut out = Vec::new();
    let due = |c: &regex::Captures| c.get(0).map(|m| still_due(m.as_str(), &text[m.end()..])).unwrap_or(false);
    for c in deadline_re().captures_iter(text).filter(|c| due(c)) {
        let g = |a: usize, b: usize| c.get(a).or_else(|| c.get(b)).and_then(|m| m.as_str().parse::<u32>().ok()).unwrap_or(0);
        out.push((g(1, 4) as i32, g(2, 5), g(3, 6)));
    }
    for c in short_deadline_re().captures_iter(text).filter(|c| due(c)) {
        let g = |ids: [usize; 4]| ids.iter().find_map(|i| c.get(*i)).and_then(|m| m.as_str().parse::<u32>().ok());
        let (month, day) = (g([2, 4, 7, 9]).unwrap_or(0), g([3, 5, 8, 10]).unwrap_or(0));
        out.push(match c.get(1).or_else(|| c.get(6)).and_then(|m| m.as_str().parse().ok()) {
            Some(year) => (year, month, day),
            None => likely_year(month, day, today),
        });
    }
    out.retain(|d| (1..=12).contains(&d.1) && (1..=31).contains(&d.2));
    out
}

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
            if let Some(d) = deadlines(&line.plain, today).into_iter().max().filter(|d| *d < today) {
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
                out.push(Finding { kind: "settings", file, line, target: String::new(), message, counted: true, old: false, tool });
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
                        old: false,
                        tool: tool.clone(),
                    });
                }
            }
        }
    }
    (out, checked)
}

pub const MEMORY_CHARS: usize = 25_000;
pub const MEMORY_LINES: usize = 200;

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
                out.push(Finding { kind: "format", file: display(scope, &doc.path), line: 1, target: "frontmatter".into(), message: m, counted: true, old: false, tool: Tool::Antigravity.label().into() });
            }
        }
        let bytes = doc.text.len();
        if doc.group == Group::Memory && doc.start {
            let (chars, lines) = (doc.text.chars().count(), doc.text.lines().count());
            if chars > MEMORY_CHARS || lines > MEMORY_LINES {
                out.push(Finding {
                    kind: "size",
                    file: display(scope, &doc.path),
                    line: 0,
                    target: "memory".into(),
                    message: format!("{} characters in {} lines; Claude Code reads only the first {} lines or about {} characters of MEMORY.md, so the rest is cut off", chars, lines, MEMORY_LINES, MEMORY_CHARS),
                    counted: true,
                    old: false,
                    tool: Tool::Claude.label().into(),
                });
            }
        }
        if doc.tools.contains(&Tool::Codex) && doc.instruction && bytes > scope.codex_limit {
            out.push(Finding {
                kind: "size",
                file: display(scope, &doc.path),
                line: 0,
                target: "codex".into(),
                message: format!("{} bytes; Codex reads at most {} bytes of instruction files (project_doc_max_bytes)", bytes, scope.codex_limit),
                counted: true,
                old: false,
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
                old: false,
                tool: Tool::Antigravity.label().into(),
            });
        }
    }
    out
}
