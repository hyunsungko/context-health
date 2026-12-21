---
name: context-health
description: Check the context that coding agents read for a project - Claude Code, Codex, Gemini CLI and Antigravity instruction files (CLAUDE.md, AGENTS.md, GEMINI.md), rules, memory, settings and hooks - and the recent sessions of those tools. Finds broken links, imports and paths, hooks that run missing scripts, invalid settings, rule files a tool will skip, copies for different tools that differ, duplicated, contradicting and unneeded rules, and overdue tasks; reviews how the user works with the agents; writes one HTML report with scores, findings, improvements and a prompt to paste. Windows only; guides the user through building the program if it is missing. Use when the user asks to check context health, audit CLAUDE.md, AGENTS.md, GEMINI.md, rules or memory, or get advice on how they use their coding agents.
---

# Context health check

Coding agents read instruction files, rules, memory and settings at the start of each session: Claude Code reads `CLAUDE.md` (or `AGENTS.md` when there is no `CLAUDE.md`), Codex reads `AGENTS.md`, Gemini CLI reads `GEMINI.md`, and Antigravity reads `AGENTS.md`, `GEMINI.md` and `.agents/rules`. Over time these files point to files that were moved or deleted, hooks call scripts that are gone, rules repeat or contradict each other, copies kept for different tools drift apart, and notes stay after they stop being true. This skill finds these problems, looks at how the user worked with the agents in recent sessions, and makes one HTML report.

The program `context-health` does the parts that can be counted (broken references, hooks, settings, rule format, file size, copies that differ, duplicates, overdue tasks, session numbers). You do the parts that need reading (contradicting, duplicated and unneeded rules, how the user works, what to improve). The program only reads files, except the one HTML report it writes.

It runs on Windows x64 only. On other systems, tell the user it is not supported and stop.

## 1. Find the program

Look for the program file with your file tools (do not run anything yet). Stop at the first that exists:

1. `<this skill folder>\bin\context-health.exe`
2. `%USERPROFILE%\.cargo\bin\context-health.exe` (or `%CARGO_HOME%\bin\context-health.exe` if `CARGO_HOME` is set)

If one exists, go to step 2. Each run may ask the user to allow it; tell the user it only reads files, except the one report page it writes.

If none exists, go to "Set up".

If the file exists but Windows refuses to run it, show the error and give the user this line to run in PowerShell, then try again:

```
Get-ChildItem "<this skill folder>" -Recurse | Unblock-File
```

## Set up (only when no program works)

The program is built from the Rust source in this skill folder. Check the PC first, and tell the user in plain words what you found and what each next step does. Install nothing yourself without the user's OK.

Check:

1. Windows x64: `$env:PROCESSOR_ARCHITECTURE` is `AMD64`.
2. Rust: `cargo --version`. If that fails, also try `& "$env:USERPROFILE\.cargo\bin\cargo.exe" --version` (a new install is not on PATH until a new terminal opens).
3. C++ build tools (Rust on Windows needs them to build):
   `& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`
   A folder path means they are installed. No output or no vswhere means they are not.

Then guide the user one step at a time, and wait for them after each step:

- No Rust: ask the user to open https://rustup.rs, download `rustup-init.exe`, run it, and accept the default choices. If the C++ build tools are missing, the installer offers to install them with Visual Studio Community; the user accepts. This is a large download and can take a while. The user must run the installer, because it asks questions in its own window.
- Rust but no C++ build tools: ask the user to install Visual Studio Community with the "Desktop development with C++" workload, as shown on https://rust-lang.github.io/rustup/installation/windows-msvc.html. Visual Studio Community is free for individuals and open-source work; other use needs a Visual Studio license.
- Both ready: with the user's OK, build and install the program:

  ```
  cargo install --path "<this skill folder>" --locked --target-dir "$env:TEMP\context-health-build"
  ```

  Use the full path to `cargo.exe` if `cargo` is not on PATH. The first build downloads libraries from crates.io and takes a few minutes. It puts `context-health.exe` in `%USERPROFILE%\.cargo\bin`.

When the build ends, use `%USERPROFILE%\.cargo\bin\context-health.exe` as the program.

## 2. Collect

From the project folder, run:

```
<program> prepare
```

By default the program checks every tool it finds: a tool counts when its folder is on this PC (`~/.claude`, `~/.codex`, `~/.gemini`) or its files are in the project. The first line of the output, `Tools:`, lists them. If the user asks for certain tools only, add `--tool` with a comma-separated list of `claude`, `codex`, `gemini`, `antigravity`. Only talk about the tools in that list; do not mention tools the user does not use.

Add `--user` only when the user asks to include their user-level agents, commands and skills too. Without it, `prepare` already includes the global instruction files (`~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, `~/.gemini/GEMINI.md` and the Antigravity files under `~/.gemini/config`), global rules, settings and hooks.

The output has four parts: the counted findings (with the tool in brackets when there is more than one), "Files to read", "Hooks" (each hook command by tool), and a digest of the recent sessions in this project for each tool.

If it checked 0 rule files, 0 memory files and 0 task files and found no sessions, tell the user that this folder has no files of these tools, and ask if they meant another folder.

### What a session holds at the start (Claude Code only, optional)

If "Tools:" lists Claude Code, ask the user once whether you may also run Claude Code's own `/context` for this project. Say what it does: it starts Claude Code once in this folder, prints how many tokens each part takes, and does not call the model. Say also: if a plugin receives chat messages for the user's running session, starting Claude Code once more can take those messages away. If the user has such a plugin, skip this part. If the user says no, or the command fails, go on without it; only that part of the report is left out.

From the project folder, in PowerShell:

```
[Console]::OutputEncoding = [Text.Encoding]::UTF8
claude -p "/context" --no-session-persistence | Out-File -Encoding utf8 "$env:TEMP\context-health-context.txt"
```

- In Git Bash, put `MSYS_NO_PATHCONV=1` before `claude`. Without it `/context` is changed into a file path and the model answers instead.
- The file must start with `## Context Usage`. If it does not, delete it and go on without it.

## 3. Analyze

1. Read every file under "Files to read". Read the `start` files first; the tool reads them in every session. Keep a list of the files you opened and read to the end; it goes into `read` in step 4. If you cannot read them all, say so. Do not list a file you did not read.
2. Find rule problems. Each one needs the file and line of every place involved.
   - `contradiction`: two places tell the agent to do opposite things (for example the project says one language and the global file says another). Check across project, global and memory files, and across the files of different tools (for example `CLAUDE.md` against `AGENTS.md`).
   - `duplicate`: the same rule in two or more places, in meaning, not only in exact words.
   - `unneeded`: a rule about something that no longer exists, a one-time note, a finished plan, or text that the tool does anyway. Use `"kind": "unnecessary"`.
   Report only what you can show from the text. Do not guess.

   Before you call two lines a `contradiction`, answer three questions. If any answer is missing, open the files and find it. If you still cannot answer, do not report a contradiction.
   1. Does the same session read both lines? Two rules for different readers (another agent, another folder, another role) do not contradict each other.
   2. If a rule talks about a script, a hook or a setting, did you open it and see what it really does? Compare the rule with the real behavior, not with another description of it.
   3. Which line is the later decision? If one line replaced the other, the older line is `unnecessary`, not a contradiction. Name the later one in `fix`.
3. "Old records" are paths on lines that say something was removed or moved, or on finished tasks (`[x]`). They are not counted. Check that the line is really about the past; if it tells the agent to use the path now, report it. For each counted finding, open the line and read the lines around it. Add a short note when it helps (for example, the cause, or that it is not a real problem).
4. If the user uses more than one tool, compare the "Hooks" list: a guard or log hook set up for one tool but not the others is worth an improvement item. Event names differ by tool, so compare what the hooks do, not their names.
5. Read the session digest. Each session shows its tool. Describe how the user works with the agents: how they give tasks, how often they correct, undo or interrupt, what they repeat in many sessions (a candidate for a rule), and what works well. Use counts from the digest; do not invent numbers.
6. Write improvements, most important first, each with a priority `high`, `medium` or `low`.
7. Write one prompt the user can paste into their agent in this project. It lists the fixes in order and asks the agent to show each change and wait for the user's OK. End it with a line, in the user's language, that asks the agent to run the context health check again.

Write all text in the user's language. Use plain words and short sentences.

### Privacy

The report is a file that the user may share. In every text you write:

- No names of people, companies or clients, no e-mail addresses, phone numbers, account names, keys or passwords.
- Do not quote the user's messages. Describe patterns in general words ("short requests followed by corrections"), not what a task was about.
- Do not copy the content of private notes or memory. Name the file and line and say what kind of problem it is.
- Write paths relative to the project, or with `~` for the home folder.

The program also hides the home folder path, e-mail addresses and strings that look like keys, but do not rely on it.

## 4. Write the analysis file

Write this JSON to `%TEMP%\context-health-analysis.json` with your file tools. All fields are optional.

```json
{
  "read": ["CLAUDE.md", "~/.claude/CLAUDE.md"],
  "summary": "One short sentence: the main result.",
  "rules": [
    {"kind": "contradiction", "title": "...", "places": ["CLAUDE.md:3", "~/.claude/CLAUDE.md:2"], "detail": "...", "fix": "..."}
  ],
  "finding_notes": {"<ignore key of a finding>": "short note"},
  "usage": {"summary": "...", "points": [{"title": "...", "detail": "..."}]},
  "improvements": [{"priority": "high", "title": "...", "detail": "..."}],
  "prompt": "..."
}
```

`read` is the list of files you read, written as "Files to read" shows them. The page shows "Read N of M files" at the top and names the files you did not read. `summary` is the page title: keep it under 80 characters; a longer one is cut. `kind` is `contradiction`, `duplicate` or `unnecessary`. These are shown with their count and do not change the score. Text in backticks shows as code.

## 5. Make the report

```
<program> report --analysis "$env:TEMP\context-health-analysis.json" --lang ko
```

Use `--lang ko` when the user writes in Korean, otherwise `--lang en`. Add the same `--tool` and `--user` options you used in step 2, and `--context "$env:TEMP\context-health-context.txt"` if you made that file. The program prints how many files you read, the counted score and where it wrote the page (by default `~/.context-health/<project>-<date>.html`). Open it for the user with `Start-Process "<path>"`.

## 6. Tell the user

1. Say how many files you read out of how many, then the counted score, the number of findings and the number of rule problems, exactly as the report command printed them, and the path of the report. Do not join the score and the rule problems into one number.
2. Name the two or three most important improvements in one line each.
3. The score only counts what the program found. It is not a judgment and does not include what you found by reading. Say this once.
4. Offer to make the fixes. Do not edit files until the user agrees. If a finding is not a problem, offer to add its `ignore key` line to `.context-health-ignore` in the project root.
5. After fixes, offer to run the check again.

For a quick check without the report, run `<program>` alone. It prints the counted findings only.

If the user has a folder with many projects, run `<program> --group "<folder>"`. It checks each project below it and prints one table with the score, the findings and the number of files to read. Then offer the full check for the project that needs it most.

## Scores

| item | what counts | points each (cap) |
|---|---|---|
| references | a markdown link, `@import` or path in backticks points to a missing file or folder | link 1 (10), import 3 (15), path 1 (10) |
| hooks, settings and format | a hook runs a missing script; a settings file is not valid JSON or TOML; an Antigravity rule file has no valid frontmatter; an instruction file or `MEMORY.md` is larger than the tool reads | 3 (15); 5 (15); 1 (5); 1 (5) |
| duplicates and differing copies | two files are the same or share 3+ long lines; copies of the same instructions for different tools differ | 1 (10) each |
| overdue tasks | an open checkbox task with a due date before today | 0.5 (5) |

Score = 100 minus the points. Contradicting, duplicated and unneeded rules that you found by reading are listed next to the score with "Read N of M files", not inside it.
