pub struct Line {
    pub no: usize,
    pub raw: String,
    pub plain: String,
    pub spans: Vec<String>,
    pub block: bool,
}

pub fn lines(text: &str) -> Vec<Line> {
    all_lines(text).into_iter().filter(|l| !l.block).collect()
}

pub fn all_lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    let mut front = text.lines().next().map(|l| l.trim_end() == "---").unwrap_or(false);
    for (i, raw) in text.lines().enumerate() {
        let no = i + 1;
        let t = raw.trim_start();
        if front {
            if no > 1 && t.trim_end() == "---" {
                front = false;
            }
            continue;
        }
        if let Some(mark) = &fence {
            if t.starts_with(mark.as_str()) && t[mark.len()..].trim().is_empty() {
                fence = None;
            } else {
                out.push(Line { no, raw: raw.to_string(), plain: String::new(), spans: vec![raw.trim().to_string()], block: true });
            }
            continue;
        }
        if let Some(c) = t.chars().next().filter(|c| *c == '`' || *c == '~') {
            let mark: String = t.chars().take_while(|x| *x == c).collect();
            if mark.len() >= 3 {
                fence = Some(mark);
                continue;
            }
        }
        let (plain, spans) = split_code(raw);
        out.push(Line { no, raw: raw.to_string(), plain, spans, block: false });
    }
    out
}

fn split_code(line: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut plain = String::with_capacity(line.len());
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '`' {
            plain.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == '`' {
            i += 1;
        }
        let n = i - start;
        let mut j = i;
        let mut close = None;
        while j < chars.len() {
            if chars[j] == '`' {
                let s = j;
                while j < chars.len() && chars[j] == '`' {
                    j += 1;
                }
                if j - s == n {
                    close = Some((s, j));
                    break;
                }
            } else {
                j += 1;
            }
        }
        match close {
            Some((s, e)) => {
                let inner: String = chars[i..s].iter().collect();
                spans.push(inner.trim().to_string());
                for _ in start..e {
                    plain.push(' ');
                }
                i = e;
            }
            None => {
                for c in &chars[start..i] {
                    plain.push(*c);
                }
            }
        }
    }
    (plain, spans)
}
