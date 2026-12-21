# context-health

A skill for coding agents - Claude Code, Codex, Gemini CLI and Antigravity - that checks the instruction files, rules, memory, settings and hooks these tools read for a project, looks at how you worked with them in recent sessions, and gives you one HTML report with scores, problems, what to improve and a prompt to paste into your agent. Windows x64 only.

## What it is

Coding agents read your instructions from files at the start of every session: Claude Code reads `CLAUDE.md`, Codex reads `AGENTS.md`, Gemini CLI reads `GEMINI.md`, and Antigravity reads `AGENTS.md`, `GEMINI.md` and `.agents/rules`. Over time these files go out of date: they link to files that were moved or deleted, hooks call scripts that are gone, rules repeat or contradict each other, copies kept for different tools drift apart, and notes stay after they stop being true. The agent still reads all of it.

The skill has two parts:

- a small program that counts what can be counted: broken links, imports and paths, hooks that run missing scripts, settings files that are not valid, rule files a tool will skip, instruction files larger than a tool reads, copies for different tools that differ, duplicated files, overdue tasks, the size of what is read at session start, and numbers from your recent sessions;
- your agent, which reads your rules and recent sessions and finds what needs reading: rules that contradict each other, repeat each other or are no longer needed, how you give tasks, and what to improve.

It checks every tool it finds: a tool counts when its folder is on your PC (`~/.claude`, `~/.codex`, `~/.gemini`) or its files are in the project. You can also name the tools ("check context health for Codex only"). If you use one tool, you see only that tool.

| tool | instruction files | rules, skills | settings and hooks | recent sessions |
|---|---|---|---|---|
| Claude Code | `CLAUDE.md`, `CLAUDE.local.md`, the same files in the folders above, `AGENTS.md` when there is no such `CLAUDE.md`, `~/.claude/CLAUDE.md` | `.claude/rules`, agents, commands, skills; auto memory | `.claude/settings*.json`, `~/.claude/settings.json` | `~/.claude/projects/<project>/*.jsonl` |
| Codex | `AGENTS.md`, `AGENTS.override.md`, fallback names from `config.toml`, from the Git root down to the project, `~/.codex/AGENTS.md` | `.agents/skills`, `~/.agents/skills` | `.codex/config.toml`, `.codex/hooks.json`, `~/.codex/config.toml`, `~/.codex/hooks.json` | `~/.codex/sessions/**/rollout-*.jsonl` for this folder |
| Gemini CLI | `GEMINI.md` (or the names in `context.fileName`), also in the folders above up to the Git root, `~/.gemini/GEMINI.md` | `.gemini/skills`, `.agents/skills`, `~/.gemini/skills` | `.gemini/settings.json`, `~/.gemini/settings.json` | `~/.gemini/tmp/<project>/chats/*.jsonl` |
| Antigravity | `AGENTS.md`, `GEMINI.md`, `.agents/AGENTS.md`, `~/.gemini/GEMINI.md`, `~/.gemini/config/AGENTS.md` | `.agents/rules`, `.agent/rules`, `~/.gemini/config/rules`, skills | `.agents/hooks.json`, `~/.gemini/config/hooks.json` | Antigravity CLI conversations for this folder |

It also reads `TODO.md`, `TASKS.md`, `STATUS.md` and `ROADMAP.md` in the project. Global agents, commands and skills are read only if you ask for your whole setup.

## When to use it

- Your instructions have grown over months and you are not sure they are still correct or agree with each other.
- You moved or renamed folders, and links in `CLAUDE.md` or rules may now point to nothing.
- A hook shows errors, or you removed scripts that settings may still call.
- You often correct or undo the agent's work and want to know what to change.
- You use more than one agent and keep a copy of your instructions for each.
- Before you share a project or your setup with someone else.

## What you get

One HTML page, opened in your browser (saved by default in `~/.context-health/<project>-<date>.html`). At the top it says how many of your files the agent read ("Read N of M files") and names the ones it did not read.

- **Scores**: a total score of what the program counted and a score for each item (references; hooks, settings and format; duplicates and differing copies; overdue tasks), the number of contradicting, duplicated and unneeded rules your agent found by reading (not in the score), and the files read at the start of every session with their size. If you let the agent run Claude Code's `/context`, it also shows the tokens each part takes at the start and how many skills are listed without their description.
- **Findings**: each problem the program found, with its file and line and your agent's note, and old records (paths on lines that say something was removed or moved, or on finished tasks). If you use more than one tool, each row shows the tool.
- **Rules**: contradicting, duplicated and unneeded rules, where they are, and how to fix them.
- **How you use your agents**: numbers from recent sessions (messages you wrote, tool calls, interrupts, sessions by tool) and what your agent noticed.
- **What to improve**: a list, most important first.
- **Prompt to paste**: a prompt with a copy button. Paste it into your agent to make the fixes one by one, with your OK.

The page does not quote your messages. Paths under your home folder are shown as `~`, and e-mail addresses and strings that look like keys are hidden. The page loads nothing from the internet. The program only reads files, except this one page, and sends nothing anywhere. Your agent changes your files only when you agree.

## How to use it

1. Install the plugin (below).
2. Open your agent (Claude Code, Codex, Gemini CLI or Antigravity) in the project folder you want to check.
3. Say "check context health". To include your user-level agents, commands and skills, say "check my whole setup".
4. Allow the agent to run the program when it asks. The agent reads your files and sessions; this takes a few minutes.
5. The report opens in your browser. The agent also tells you the score and the most important fixes. No file has changed yet.
6. Say "fix it" for the fixes you want, or paste the prompt from the report. For a finding that is not a problem, say so; the agent adds it to `.context-health-ignore`.
7. Ask the agent to check again.

## Quick check without the report

Run the program alone for the counted findings only. Output for a small demo project (only the folder path was replaced):

```
> context-health.exe --today 2026-06-15
context-health 0.4.0  C:\work\my-app
Tools: Claude Code
Checked 1 rule files, 0 memory files, 1 task files, 1 settings files (2 hook commands). Date 2026-06-15.
Memory folder: none found for this project

Score: 91/100  (100 minus the points below; it counts findings, it does not judge them)
  -3     1 x 3  hook or status line runs a missing file (cap 15)
  -3     1 x 3  @import points to a missing file (cap 15)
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

Not checked: whether hooks run correctly (only that their files exist); contradictions in meaning between rules; plugins, extensions, MCP servers and enterprise policy files; Codex memories, Gemini private memory and Antigravity knowledge items (state the tools generate); Antigravity App and IDE conversations (only the CLI's are read); whether a path that is only named (not linked) is meant to exist yet; whether the agent really read the files it lists as read.
```

Each finding shows an `ignore key`. Put that line in `.context-health-ignore` in the project root to hide it.

## Install

### Claude Code

In Claude Code, type:

```
/plugin install context-health --marketplace hyunsungko/context-health
```

On older Claude Code versions, use two lines:

```
/plugin marketplace add hyunsungko/context-health
/plugin install context-health@context-health
```

To update later: `/plugin marketplace update context-health`, then `/plugin update context-health@context-health`.

### Codex

In a terminal:

```
codex plugin marketplace add hyunsungko/context-health
codex plugin add context-health@context-health
```

To update later: `codex plugin marketplace upgrade context-health`.

### Gemini CLI

In a terminal:

```
gemini extensions install https://github.com/hyunsungko/context-health
```

When it asks whether to trust the folder, answer `y`. To update later: `gemini extensions update context-health`.

Note: Google says Gemini CLI was replaced by Antigravity CLI for unpaid and Google One accounts on June 18, 2026. If Gemini CLI says your client is no longer supported, use Antigravity.

### Antigravity

In a terminal:

```
agy plugin install https://github.com/hyunsungko/context-health
```

### After installing

Open the agent in a project folder (start a new session if one was open) and ask it to "check context health".

### As a plain skill

Copy the folder `skills/context-health` from this repository into your agent's skill folder: `%USERPROFILE%\.claude\skills\` (Claude Code), `%USERPROFILE%\.agents\skills\` (Codex, Gemini CLI) or `%USERPROFILE%\.gemini\config\skills\` (Antigravity). `SKILL.md` must be directly in the `context-health` folder. For example, for Claude Code in PowerShell:

```
git clone https://github.com/hyunsungko/context-health "$env:TEMP\context-health"
Copy-Item "$env:TEMP\context-health\skills\context-health" "$env:USERPROFILE\.claude\skills\context-health" -Recurse
```

### The program

The skill folder includes a ready-built program (`bin\context-health.exe`), so you do not need Rust or the Visual C++ runtime. If the program is missing or you prefer to build it yourself, the skill checks your PC and guides you step by step: installing Rust from https://rustup.rs, the Visual Studio C++ build tools if they are missing (see https://rust-lang.github.io/rustup/installation/windows-msvc.html), and then `cargo install`. You run the installers yourself; the agent builds the program when you agree.

### If Windows blocks the program

If you downloaded the files with a browser, Windows may mark them as "from the internet" and refuse to run `context-health.exe`. Remove the mark in PowerShell (use the skill folder path that your agent shows you) and try again:

```
Get-ChildItem "<skill folder>" -Recurse | Unblock-File
```

To rebuild `bin\context-health.exe` from source for a release, install Rust and run `build-bin.ps1` in `skills/context-health`.

## Options

```
context-health.exe [PROJECT_DIR] [options]            check and print the counted findings
context-health.exe prepare [PROJECT_DIR] [options]    findings, the files to read and a digest of recent sessions (for the agent)
context-health.exe report [PROJECT_DIR] [options]     write the HTML report
context-health.exe --group FOLDER [options]           check every project below FOLDER and print one table
```

- `--tool LIST` chooses the tools: a comma-separated list of `claude`, `codex`, `gemini`, `antigravity`, or `auto` (the default).
- `--user` also checks your user-level agents, commands and skills (and, for the plain check, the global instruction files, rules, settings and hooks, which `prepare` and `report` always include).
- `--all` lists paths that could not be judged. These are not counted.
- `--json` prints JSON (plain check).
- `--today` sets the date for overdue tasks. The default is today's date on this PC.
- `--sessions N` reads the last N sessions (default 10).
- `--analysis FILE` is the JSON file the agent writes for `report`. Without it, the page shows only what the program counted.
- `--context FILE` is the text that Claude Code's `/context` prints, for `report`. Without it, that part is left out.
- `--group FOLDER` checks each project below the folder (a folder with `.git` or agent files, down to 4 levels), also those that the outer `.gitignore` hides. `--json` works here too.
- `--out FILE` and `--lang en|ko` set where the page is written and the language of its labels.
- `--home DIR`, `--claude-dir DIR` and `--codex-home DIR` point to other folders than your own (by default `USERPROFILE`, `CLAUDE_CONFIG_DIR` or `~/.claude`, and `CODEX_HOME` or `~/.codex`).

Exit code 0 means the program ran (whatever the score). Exit code 2 means bad arguments, an unknown tool, a missing folder or an analysis file that is not valid JSON.

## How it avoids false alarms

A path is counted only when the tool is fairly sure it should exist:

- markdown links and `@imports` are resolved the way Claude Code and markdown resolve them, so a missing target is counted;
- an absolute path (`C:\...`, `~/...`), file or folder, is checked on every line, in backticks or not, and counted when a folder above it exists (the top of a drive and your home folder do not count as such a folder);
- a relative path in backticks is counted when its parent folder exists but the file does not;
- a missing path on a line that says something was removed, renamed or moved, or on a finished task (`[x]`), is listed as an old record, not counted;
- a relative path is skipped when it matches `.gitignore`, matches the end of a real file path elsewhere in the project, contains placeholders (`<name>`, `*`, `YYYY`), is a URL, sits in a fenced code block, or is on a line that says the file is created later;
- missing relative folders, dotfiles directly in your home folder (such as `~/.env`) and absolute paths in fenced code blocks are listed as "could not judge", not counted;
- a `CLAUDE.md` and `AGENTS.md` with the same content in the same folder are treated as an intended mirror;
- a file that is reached by two paths (a linked folder) is counted once;
- a date with `까지` is not a due date when the words after it say that the thing is done (`6/3까지 완성함`).

In the session numbers, messages from hooks, background tasks, schedules, other sessions, chat channels and `claude -p` scripts are not counted as yours. A text that starts the same way three or more times is also taken as automatic and shown separately. A schedule that types a different text each time cannot be told from you.

## Changed in 0.4.0

Scores can differ from 0.3.0. They can go down because absolute paths and missing folders that 0.3.0 passed over are now counted, `6/10까지` style due dates are read, a `MEMORY.md` that is too long is reported, and instruction files in the folders above the project are checked too. They can go up because rules your agent found by reading are now shown next to the score instead of taking points from it, and a linked file is counted once.

## Not checked

- whether hooks run correctly (only that their script files exist)
- plugins, extensions, MCP servers and enterprise policy files
- Codex memories, Gemini private memory and Antigravity knowledge items (state the tools generate themselves)
- Antigravity App and IDE conversations (only the Antigravity CLI's are read)
- contradicting and unneeded rules are found by your agent reading the files, not by the program, so they can be missed or wrong; check them before you change anything

## License

MIT
