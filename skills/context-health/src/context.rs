use crate::scope::{front_value, read_text, Scope};
use std::collections::HashMap;
use std::path::Path;

pub struct Category {
    pub name: String,
    pub tokens: String,
    pub percent: String,
}

#[derive(Default)]
pub struct Loaded {
    pub total: String,
    pub categories: Vec<Category>,
    pub skills: usize,
    pub skills_without_text: usize,
    pub skills_unknown: usize,
}

const LONG_DESCRIPTION: usize = 100;

fn decode(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE][..]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        return Ok(String::from_utf16_lossy(&units).replace("\r\n", "\n"));
    }
    read_text(path)
}

fn rows<'a>(text: &'a str, title: &str) -> Vec<Vec<&'a str>> {
    text.lines()
        .skip_while(|l| l.trim() != title)
        .skip(1)
        .take_while(|l| !l.starts_with('#'))
        .filter(|l| l.trim_start().starts_with('|'))
        .skip(2)
        .map(|l| l.trim().trim_matches('|').split('|').map(str::trim).collect())
        .collect()
}

fn description_chars(text: &str) -> usize {
    let mut size = 0;
    let mut inside = false;
    for l in text.lines().skip(1).take_while(|l| l.trim() != "---") {
        if !l.starts_with([' ', '\t']) {
            inside = l.starts_with("description:") || l.starts_with("when_to_use:");
        }
        if inside {
            size += l.trim().trim_start_matches("description:").trim_start_matches("when_to_use:").trim().chars().count();
        }
    }
    size
}

fn known_descriptions(sc: &Scope) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    let above = sc.root.ancestors().filter(|d| d.parent().is_some()).map(|d| d.join(".claude"));
    for dir in std::iter::once(sc.claude.clone()).chain(above).map(|d| d.join("skills")) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Ok(text) = read_text(&e.path().join("SKILL.md")) {
                let size = description_chars(&text);
                out.insert(e.file_name().to_string_lossy().to_lowercase(), size);
                if let Some(name) = front_value(&text, "name") {
                    out.insert(name.to_lowercase(), size);
                }
            }
        }
    }
    out
}

pub fn read(path: &Path, sc: &Scope) -> Result<Loaded, String> {
    let text = decode(path)?;
    let mut out = Loaded { total: text.lines().find_map(|l| l.trim().strip_prefix("**Tokens:**")).unwrap_or("").trim().to_string(), ..Default::default() };
    for r in rows(&text, "### Estimated usage by category") {
        if let [name, tokens, percent] = r[..] {
            if name != "Free space" && name != "Autocompact buffer" {
                out.categories.push(Category { name: name.into(), tokens: tokens.into(), percent: percent.into() });
            }
        }
    }
    if out.categories.is_empty() {
        return Err("it does not hold the table that /context prints".into());
    }
    let known = known_descriptions(sc);
    for r in rows(&text, "### Skills") {
        let [name, _, tokens] = r[..] else { continue };
        out.skills += 1;
        if tokens.starts_with('<') {
            match known.get(&name.to_lowercase()) {
                Some(n) if *n >= LONG_DESCRIPTION => out.skills_without_text += 1,
                Some(_) => {}
                None => out.skills_unknown += 1,
            }
        }
    }
    Ok(out)
}
