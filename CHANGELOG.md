# Changelog

Earlier release notes are the tag annotations (`git tag -n99`).

## [0.1.0-rc.6]

Changes since rc.5.

### Owned Claude call (the default)
- PRISM now writes the Claude Code call itself (`[harness] claude_call = "owned"`, the default): its own
  short system prompt (`.prism/prompts/shared/claude-system.md`, editable), `--setting-sources ""` and
  per-role tools (`Bash,Read,Edit,Write,Grep` for roles that edit, `Bash,Read,Grep` for QA, milestone
  and acceptance reviewers, the planner and plan generation). Over 240 Haiku runs it cost x0.72
  (input tokens x0.63, turns x0.94) with the same fixes, and missed the final signal less often
  (1 of 120 against 6 of 120). `claude_call = "default"` keeps Claude Code's own system prompt and
  the rc.5 flags. The owned call also sets `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, because Claude Code
  loads its auto-memory even with no setting sources. A `claude_tools` list you changed still wins. `prism doctor --claude-call` makes one
  cheap call with the exact flags and prints the context tokens (warns above 7k owned, 12k default).

### Models and the UI guide
- A fresh project starts on `claude-sonnet` (planning) and `claude-haiku` (building) instead of fixed
  versions, so a new Claude release is used without a PRISM release. An exact Claude id
  (`claude-opus-5-5`) is accepted whenever its family is available; Claude Code rejects a wrong one at
  no cost. `claude-fable` is passed to Claude Code as `fable`.
- The UI guide for built apps follows the owner's house style: running is yellow (amber in dark
  themes), "needs you" is red like failures because both need the person (told apart by icon, word
  and badge), content spans the window with only long reading text wrapped at about 720 px, and new rules
  UI-100 to UI-106 cover density, collapsing lists, needs-you first, a "..." menu on every item, Enter
  to send with queued typing, advanced choices hidden and no command line in the GUI. PRISM's own UI
  guide (`docs/UI-GUIDE.md`) gains the same house style. PRISM's own window uses the same colours.

### Fixed
- Claude Code rejected PRISM's short model names (`claude-haiku`, `claude-sonnet`, `claude-opus`) with
  "issue with the selected model", so a promotion to `claude-sonnet` failed on the first call. PRISM now
  passes `haiku`, `sonnet` and `opus` to the Claude CLI (`--model`, `--advisor`, the doctor probe).
  Full ids and other harnesses are unchanged.

### Agents and code navigation
- Code navigation is deleted: `prism nav`, `prism context`, the `[nav]` settings, Settings > Code
  navigation, the planner's `nav` prompt flag and `shared/nav.md` are gone, and releases no longer
  bundle ripgrep and universal-ctags (the `prism-rg` and `prism-ctags` sidecars, the `tools/` folder,
  `THIRD_PARTY_LICENSES` and the ctags source archives). Three benchmarks showed more input tokens
  and no better searches, even with an exact list of the files to read. Agents use the shell and
  their AI tool's own tools. Old tickets that carry `nav` and old configs with a `[nav]` table still
  load; both are ignored.
- Claude agents may run read-only `git -C <their own worktree> status|diff|log|show`; no other folder.
- Agents may use pipes, `&&` and `;` again. Claude Code checks every part of a compound command
  against the allowlist (checked with PRISM's launch flags: `grep | head` runs, `grep && git push`
  and `cat | sh` are refused), so the old "one command at a time" line cost turns and added no
  safety. `$VAR` and `$( )` stay out: Claude cannot check them and refuses.

## [0.1.0-rc.5]

Changes since rc.4.

### Scopes and code navigation
- Scopes in the app: a scope picker, a "scope too narrow" card when an agent needs a path outside its scope,
  a navigation map, and `prism context` for a ready context pack.
- Linux AppImage: the bundled `prism`, ripgrep and universal-ctags run again (since rc.4 the packaging
  step broke them and they crashed at start).

### Domain packs
- Packs teach PRISM a domain with flows, experts and tools: `prism pack install`, `check` and `run`, an
  Add-ons screen in Settings, and a person's approval of a native pack (see `docs/PACKS.md`).
- A pack gate's verdict is the command's exit code.
- `prism detect` reports what a workspace is made of.
- The first pack, `prism-pack-sv` (SystemVerilog/RTL, Linux only), is published separately at
  <https://github.com/speck0413/prism-pack-sv>.

### Escalation and stuck work
- Promotion to a stronger model needs your approval: a "Promote to <model>?" card with a cost estimate
  (`prism ticket resolve <id> --note approve|decline`). Ladders use only models you can use. See
  `docs/ESCALATION.md`.
- Anti-spiral card: a step that fails as many times in a row as its round limit stops and asks you.
- Every agent run saves a log (for Claude: the final result and error output); the cards and Details
  have an Open log button, and `prism status <ticket>` lists the runs.
- A command's full output is saved on disk; the agent gets its path and the last 40 lines.
- Removed output guessing: PRISM no longer tries to interpret agent output it was not told to read.

### Cost
- The spending cap fails closed: if the cost cannot be known, no new dispatch starts.
- Type a price for any model in Settings (saved to `.prism/pricing.toml`); manual prices always win.
- AWS pricing is shown as an estimate, with the manual override.
