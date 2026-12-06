# context-health

A Claude Code skill that checks the context Claude Code reads for a project, looks at how you worked with the agent in recent sessions, and gives you one HTML report with scores, problems, what to improve and a prompt to paste into your agent. Windows x64 only.

## What it is

Claude Code reads your instructions and notes from files such as `CLAUDE.md`, `.claude/rules` and its memory folder, in the project and in `~/.claude`. Over time these files go out of date: they link to files that were moved or deleted, hooks call scripts that are gone, rules repeat or contradict each other, and notes stay after they stop being true. Claude Code still reads all of it in every session.

The skill has two parts:

- a small program that counts what can be counted: broken links, `@imports` and paths, hooks that run missing scripts, duplicated files, overdue tasks, the size of what is read at session start, and numbers from your recent sessions;
- Claude, which reads your rules and recent sessions and finds what needs reading: rules that contradict each other, repeat each other or are no longer needed, how you give tasks, and what to improve.

It reads:

- `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md` (in the project and its subfolders) and `~/.claude/CLAUDE.md`
- `.claude/rules` in the project and in `~/.claude`, and the project's `.claude/agents`, `.claude/commands`, `.claude/skills`
- the project's auto memory folder (`~/.claude/projects/<project>/memory`)
- the project's recent session transcripts (`~/.claude/projects/<project>/*.jsonl`, the last 10)
- `TODO.md`, `TASKS.md`, `STATUS.md`, `ROADMAP.md`
- `.claude/settings.json`, `.claude/settings.local.json` and `~/.claude/settings.json`
- if you ask for your whole setup: also your user-level agents, commands and skills

## When to use it

- Your instructions have grown over months and you are not sure they are still correct or agree with each other.
- You moved or renamed folders, and links in `CLAUDE.md` or rules may now point to nothing.
- A hook shows errors, or you removed scripts that settings may still call.
- You often correct or undo the agent's work and want to know what to change.
- Before you share a project or your `~/.claude` setup with someone else.

## What you get

One HTML page, opened in your browser (saved by default in `~/.claude/context-health/<project>-<date>.html`). It has tabs:

- **Scores**: a total score and a score for each item (references, hooks and settings, duplicates, overdue tasks, contradicting rules, unneeded rules), and the files read at the start of every session with their size.
- **Broken references**: each finding with its file and line, and Claude's note.
- **Rules**: contradicting, duplicated and unneeded rules, where they are, and how to fix them.
- **How you use the agent**: numbers from recent sessions (messages, tool calls, interrupts) and what Claude noticed.
- **What to improve**: a list, most important first.
- **Prompt to paste**: a prompt with a copy button. Paste it into your agent to make the fixes one by one, with your OK.

The page does not quote your messages. Paths under your home folder are shown as `~`, and e-mail addresses and strings that look like keys are hidden. The page loads nothing from the internet. The program only reads files, except this one page, and sends nothing anywhere. Claude changes your files only when you agree.

## How to use it

1. Install the plugin (below).
2. Open Claude Code in the project folder you want to check.
3. Say "check context health". To include your user-level agents, commands and skills, say "check my whole setup".
4. Allow Claude Code to run the program when it asks. Claude reads your files and sessions; this takes a few minutes.
5. The report opens in your browser. Claude also tells you the score and the most important fixes. No file has changed yet.
6. Say "fix it" for the fixes you want, or paste the prompt from the report. For a finding that is not a problem, say so; Claude adds it to `.context-health-ignore`.
7. Ask Claude to check again.

## Quick check without the report

Run the program alone for the counted findings only. Output for a small demo project (only the folder path was replaced):

```
> context-health.exe --today 2026-06-15
context-health 0.2.1  C:\work\my-app
Checked 1 rule files, 0 memory files, 1 task files, 1 settings files (2 hook commands). Date 2026-06-15.
Memory folder: none found for this project

Score: 91/100  (100 minus the points below; it counts findings, it does not judge them)
  -3     1 x 3  hook or status line runs a missing file (cap 15)
  -3     1 x 3  CLAUDE.md @import points to a missing file (cap 15)
  -1     1 x 1  markdown link points to a missing file (cap 10)
  -1     1 x 1  path named in the text does not exist (cap 10)
  -0.5   1 x 0.5  open task past its due date (cap 5)

Findings (5):
  [hook] .claude/settings.json:1  PostToolUse hook runs a file that does not exist: .claude/hooks/lint.py
      ignore key: hook|.claude/settings.json|.claude/hooks/lint.py
  [import] CLAUDE.md:3  @import points to a missing file: docs/style.md
      ignore key: import|CLAUDE.md|@docs/style.md
  [link] CLAUDE.md:7  markdown link points to a missing file: docs/architecture.md
      ignore key: link|CLAUDE.md|docs/architecture.md
  [path] CLAUDE.md:6  file named in the text does not exist: src/config.rs
      ignore key: path|CLAUDE.md|src/config.rs
  [overdue] TODO.md:1  open task is past its due date 2026-06-01
      ignore key: overdue|TODO.md|2026-06-01

Not checked: whether hooks run correctly (only that their files exist); contradictions in meaning between rules; plugins, MCP servers and enterprise policy files; whether a path that is only named (not linked) is meant to exist yet.
```

Each finding shows an `ignore key`. Put that line in `.context-health-ignore` in the project root to hide it.

## Install

### As a plugin (recommended)

In Claude Code, type:

```
/plugin install context-health --marketplace hyunsungko/context-health
```

On older Claude Code versions, use two lines:

```
/plugin marketplace add hyunsungko/context-health
/plugin install context-health@context-health
```

Then open Claude Code in a project folder (start a new session if one was open) and ask it to "check context health".

To update later: `/plugin marketplace update context-health`, then `/plugin update context-health@context-health`.

### As a plain skill

Copy the folder `skills/context-health` from this repository to `%USERPROFILE%\.claude\skills\context-health`. `SKILL.md` must be directly in it. For example, in PowerShell:

```
git clone https://github.com/hyunsungko/context-health "$env:TEMP\context-health"
Copy-Item "$env:TEMP\context-health\skills\context-health" "$env:USERPROFILE\.claude\skills\context-health" -Recurse
```

### The program

The skill folder includes a ready-built program (`bin\context-health.exe`), so you do not need Rust or the Visual C++ runtime. If the program is missing or you prefer to build it yourself, the skill checks your PC and guides you step by step: installing Rust from https://rustup.rs, the Visual Studio C++ build tools if they are missing (see https://rust-lang.github.io/rustup/installation/windows-msvc.html), and then `cargo install`. You run the installers yourself; Claude builds the program when you agree.

### If Windows blocks the program

If you downloaded the files with a browser, Windows may mark them as "from the internet" and refuse to run `context-health.exe`. Remove the mark in PowerShell (use the skill folder path that Claude shows you) and try again:

```
Get-ChildItem "<skill folder>" -Recurse | Unblock-File
```

To rebuild `bin\context-health.exe` from source for a release, install Rust and run `build-bin.ps1` in `skills/context-health`.

## Options

```
context-health.exe [PROJECT_DIR] [options]            check and print the counted findings
context-health.exe prepare [PROJECT_DIR] [options]    findings, the files to read and a digest of recent sessions (for Claude)
context-health.exe report [PROJECT_DIR] [options]     write the HTML report
```

- `--user` also checks your user-level agents, commands and skills (and, for the plain check, `~/.claude/CLAUDE.md`, rules and settings, which `prepare` and `report` always include).
- `--all` lists paths that could not be judged. These are not counted.
- `--json` prints JSON (plain check).
- `--today` sets the date for overdue tasks. The default is today's date on this PC.
- `--sessions N` reads the last N sessions (default 10).
- `--analysis FILE` is the JSON file Claude writes for `report`. Without it, the page shows only what the program counted.
- `--out FILE` and `--lang en|ko` set where the page is written and the language of its labels.

Exit code 0 means the program ran (whatever the score). Exit code 2 means bad arguments, a missing folder or an analysis file that is not valid JSON.

## How it avoids false alarms

A path is counted only when the tool is fairly sure it should exist:

- markdown links and `@imports` are resolved the way Claude Code and markdown resolve them, so a missing target is counted;
- a path in backticks is counted when it is absolute, or when its parent folder exists but the file does not;
- it is skipped when it matches `.gitignore`, matches the end of a real file path elsewhere in the project, contains placeholders (`<name>`, `*`, `YYYY`), is a URL, sits in a fenced code block, or is on a line that says the file was removed, renamed, moved, or is created later;
- missing folders and dotfiles directly in your home folder (such as `~/.env`) are listed as "could not judge", not counted;
- a `CLAUDE.md` and `AGENTS.md` with the same content in the same folder are treated as an intended mirror.

## Not checked

- whether hooks run correctly (only that their script files exist)
- plugins, MCP servers and enterprise policy files
- contradicting and unneeded rules are found by Claude reading the files, not by the program, so they can be missed or wrong; check them before you change anything

## License

MIT
