//! Command preflight: before a plan is written and before a run starts, every setup, gate,
//! required, end-to-end and launch command is checked for its program being on `PATH`.
//!
//! - `python` missing while `python3` exists (and `pip` while `pip3` exists) is rewritten to the
//!   `3` spelling, deterministically; the substitution is recorded in `[preflight]` of
//!   `prism.config.toml` and printed.
//! - Any other missing program is reported once, with the install hint of the plan's matching
//!   prerequisite when there is one, instead of failing the first ticket that runs the command.
//!
//! Every function takes the `PATH` to search, so tests use a fake one.

use crate::config::PrismConfig;
use crate::dag::TicketDag;
use crate::launcher::LaunchConfig;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// `[preflight]` of `prism.config.toml`: what PRISM changed in the commands, so a person reading
/// the file knows why a command says `python3` where the plan said `python`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightRecord {
    /// One line per substitution (`python -> python3: ...`).
    #[serde(default)]
    pub substitutions: Vec<String>,
}

/// One program PRISM spelled differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Substitution {
    pub from: String,
    pub to: String,
    /// How many commands were rewritten.
    pub commands: usize,
}

impl Substitution {
    /// The line recorded in `[preflight]` and printed.
    pub fn describe(&self) -> String {
        format!(
            "`{}` is not on this computer's PATH but `{}` is: {} command(s) now use `{}`",
            self.from, self.to, self.commands, self.to
        )
    }
}

/// A program some command needs and this computer does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingProgram {
    pub program: String,
    /// The commands that start with it (at most a few, as written).
    pub commands: Vec<String>,
    /// How to get it, from the plan's prerequisites (empty when it names none).
    pub install_hint: String,
}

/// What the preflight found and changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreflightReport {
    pub substitutions: Vec<Substitution>,
    pub missing: Vec<MissingProgram>,
    /// Ticket text fields (title, description, acceptance criteria) that were rewritten.
    pub text_rewrites: usize,
}

impl PreflightReport {
    pub fn is_clean(&self) -> bool {
        self.substitutions.is_empty() && self.missing.is_empty() && self.text_rewrites == 0
    }

    /// Whether the files PRISM owns need saving again.
    pub fn changed_files(&self) -> bool {
        !self.substitutions.is_empty() || self.text_rewrites > 0
    }

    /// Plain lines for the plan summary or the run log (empty when nothing was found).
    pub fn describe(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .substitutions
            .iter()
            .map(|s| format!("Preflight: {}.", s.describe()))
            .collect();
        for m in &self.missing {
            let mut line = format!(
                "Preflight WARNING: `{}` is not installed (needed by: {}).",
                m.program,
                m.commands
                    .iter()
                    .map(|c| format!("`{c}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if !m.install_hint.is_empty() {
                line.push(' ');
                line.push_str(&m.install_hint);
            }
            lines.push(line);
        }
        lines
    }
}

/// The `PATH` of this process.
pub fn search_path() -> String {
    std::env::var("PATH").unwrap_or_default()
}

/// Whether `program` is an executable file in one of the folders of `path`.
pub fn program_exists(program: &str, path: &str) -> bool {
    if program.is_empty() {
        return false;
    }
    std::env::split_paths(path).any(|dir| {
        let candidates: Vec<std::path::PathBuf> = if cfg!(windows) {
            ["", ".exe", ".cmd", ".bat", ".com"]
                .iter()
                .map(|ext| dir.join(format!("{program}{ext}")))
                .collect()
        } else {
            vec![dir.join(program)]
        };
        candidates.iter().any(|c| is_executable_file(c))
    })
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Words the shell itself provides (or that only shape a command): never looked up on `PATH`.
const SHELL_WORDS: [&str; 33] = [
    "cd", "echo", "export", "set", "unset", "true", "false", "exit", "test", "[", "[[", "sleep",
    "source", ".", ":", "exec", "eval", "if", "then", "else", "elif", "fi", "for", "do", "done",
    "while", "case", "esac", "read", "printf", "command", "wait", "type",
];

/// Byte ranges (into `line`) of the program word of each simple command: the first word after
/// any `NAME=value` assignments, for every part split on `&&`, `||`, `;`, `|` and newlines.
fn program_spans(line: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut at_start = true;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if at_start {
            if c.is_ascii_whitespace()
                || matches!(c, b'&' | b'|' | b';' | b'(' | b')' | b'{' | b'}')
            {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'&' | b'|' | b';' | b'<' | b'>')
            {
                if matches!(bytes[i], b'"' | b'\'') && i > start {
                    break;
                }
                i += 1;
            }
            let word = &line[start..i];
            let is_assignment = word.split_once('=').is_some_and(|(name, _)| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                    && !name.starts_with(|ch: char| ch.is_ascii_digit())
            });
            if is_assignment {
                // The value may be quoted (`FOO="a b" cmd`): step over the quote.
                if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                    quote = Some(bytes[i]);
                    i += 1;
                }
                continue;
            }
            if word.starts_with(['"', '\'']) {
                // A quoted program is not analysed.
                quote = Some(word.as_bytes()[0]);
                at_start = false;
                i = start + 1;
                continue;
            }
            if !word.is_empty() {
                spans.push(start..i);
            }
            at_start = false;
            continue;
        }
        match c {
            b'"' | b'\'' => quote = Some(c),
            b'&' => {
                // `2>&1` and `&>` are redirections, not a new command.
                let redirect =
                    (i > 0 && bytes[i - 1] == b'>') || bytes.get(i + 1).is_some_and(|n| *n == b'>');
                if !redirect {
                    at_start = true;
                }
            }
            b'|' | b';' | b'\n' => at_start = true,
            _ => {}
        }
        i += 1;
    }
    spans
}

/// Whether a program word is worth looking up: a plain name (no path, expansion or redirection).
fn checkable(word: &str) -> bool {
    !word.is_empty()
        && !SHELL_WORDS.contains(&word)
        && !word.contains(['/', '$', '{', '}', '`', '*', '~', '\\', '<', '>', '!', '='])
        && !word.starts_with('-')
        && !word.chars().all(|c| c.is_ascii_digit())
}

/// The programs `command` starts, in order, without duplicates (shell words and paths left out).
pub fn programs_of(command: &str) -> Vec<String> {
    let line = crate::cmdspec::parse(command).1;
    let mut out: Vec<String> = Vec::new();
    for span in program_spans(line) {
        let word = &line[span];
        if checkable(word) && !out.iter().any(|p| p == word) {
            out.push(word.to_string());
        }
    }
    out
}

/// The `3` spelling that stands in for `program` when it is missing and the other is present.
fn substitute_for(program: &str, path: &str) -> Option<&'static str> {
    let (from, to) = match program {
        "python" => ("python", "python3"),
        "pip" => ("pip", "pip3"),
        _ => return None,
    };
    (!program_exists(from, path) && program_exists(to, path)).then_some(to)
}

/// `command` with each missing `python` / `pip` program word replaced by `python3` / `pip3`.
/// Returns the new command and the `(from, to)` pairs it used.
pub fn rewrite_command(command: &str, path: &str) -> (String, Vec<(String, String)>) {
    let line = crate::cmdspec::parse(command).1;
    let offset = command.len() - command.trim_start().len();
    let line_start = line.as_ptr() as usize - command.as_ptr() as usize;
    debug_assert!(line_start >= offset);
    let mut out = command.to_string();
    let mut used = Vec::new();
    // Back to front, so earlier ranges stay valid.
    for span in program_spans(line).into_iter().rev() {
        let word = &line[span.clone()];
        if let Some(to) = substitute_for(word, path) {
            used.push((word.to_string(), to.to_string()));
            out.replace_range(line_start + span.start..line_start + span.end, to);
        }
    }
    used.reverse();
    (out, used)
}

/// Whether the byte before `at` (skipping blanks) opens a command: line start, a quote or backtick,
/// a shell separator, a prompt `$` or a colon.
fn opens_command(text: &str, at: usize) -> bool {
    match text[..at].trim_end_matches([' ', '\t']).chars().next_back() {
        None => true,
        Some(c) => matches!(
            c,
            '\n' | '`' | '"' | '\'' | '(' | ';' | '|' | '&' | '$' | ':'
        ),
    }
}

/// `text` (ticket prose, a spec) with each missing `python` / `pip` that is used as a command
/// replaced by `python3` / `pip3`. Only a whole word counts (`python3`, `pipeline`, `python.org`
/// and `python-dev` are left alone), and only where it reads as a command: at a command start or
/// followed by a flag, a `.py` file or a pip subcommand.
pub fn rewrite_text(text: &str, path: &str) -> (String, Vec<(String, String)>) {
    let bytes = text.as_bytes();
    let word_byte = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/' | b'$');
    let mut out = String::with_capacity(text.len());
    let mut used = Vec::new();
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        // Step over the inside of multi-byte characters: `python`/`pip` are ASCII, so a match can
        // only start on a character boundary, and slicing anywhere else would panic.
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let program = ["python", "pip"]
            .into_iter()
            .find(|p| text[i..].starts_with(p));
        let Some(program) = program else {
            i += 1;
            continue;
        };
        let end = i + program.len();
        let before_ok = i == 0 || !(word_byte(bytes[i - 1]) || bytes[i - 1] == b'.');
        let after_ok = end >= bytes.len()
            || !(word_byte(bytes[end])
                || (bytes[end] == b'.'
                    && bytes
                        .get(end + 1)
                        .is_some_and(|b| b.is_ascii_alphanumeric())));
        let Some(to) = substitute_for(program, path).filter(|_| before_ok && after_ok) else {
            i = end;
            continue;
        };
        let next_word: String = text[end..]
            .trim_start_matches([' ', '\t'])
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        let next_word = next_word.trim_end_matches(['.', ',', ';', ')', '`', '"', '\'']);
        let commandish = opens_command(text, i)
            || next_word.starts_with('-')
            || next_word.ends_with(".py")
            || (program == "pip"
                && matches!(
                    next_word,
                    "install" | "uninstall" | "list" | "freeze" | "show" | "download"
                ));
        if commandish {
            out.push_str(&text[last..i]);
            out.push_str(to);
            used.push((program.to_string(), to.to_string()));
            last = end;
        }
        i = end;
    }
    out.push_str(&text[last..]);
    (out, used)
}

/// Rewrite the command mentions in the spec (`spec_path`) and `docs/PRISM-SPEC.md` under `root`.
/// Returns how many files changed.
pub fn rewrite_spec_files(root: &Path, spec_path: &str, path: &str) -> usize {
    let mut rels: Vec<String> = vec!["docs/PRISM-SPEC.md".to_string()];
    if !spec_path.trim().is_empty() && spec_path != "docs/PRISM-SPEC.md" {
        rels.push(spec_path.trim().to_string());
    }
    let mut changed = 0;
    for rel in rels {
        let Some(rel) = crate::fs_util::safe_relative_path(&rel) else {
            continue;
        };
        let file = root.join(rel);
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let (new, used) = rewrite_text(&text, path);
        if !used.is_empty() && new != text && std::fs::write(&file, new).is_ok() {
            changed += 1;
        }
    }
    changed
}

/// Rewrite the prose of every ticket (title, description, acceptance criteria) and the project
/// summary. Returns the number of changed fields.
fn rewrite_dag_text(dag: &mut TicketDag, path: &str) -> (usize, Vec<(String, String)>) {
    let mut changed = 0;
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut fix = |field: &mut String| {
        let (new, used) = rewrite_text(field, path);
        if !used.is_empty() && new != *field {
            *field = new;
            changed += 1;
            for pair in used {
                if !pairs.contains(&pair) {
                    pairs.push(pair);
                }
            }
        }
    };
    fix(&mut dag.project_summary);
    for ticket in &mut dag.tickets {
        fix(&mut ticket.title);
        fix(&mut ticket.description);
        ticket.acceptance_criteria.iter_mut().for_each(&mut fix);
    }
    (changed, pairs)
}

/// Every command string the plan, the configuration and the launch file will run.
fn for_each_command(
    config: &mut PrismConfig,
    dag: &mut TicketDag,
    launch: Option<&mut LaunchConfig>,
    f: &mut dyn FnMut(&mut String),
) {
    let machines = &mut config.state_machines;
    for state in machines
        .implementation
        .states
        .iter_mut()
        .chain(machines.planning.states.iter_mut())
    {
        state.required_commands.iter_mut().for_each(&mut *f);
        state.required_failing_commands.iter_mut().for_each(&mut *f);
    }
    config.git.merge_gate_commands.iter_mut().for_each(&mut *f);
    if let Some(Some(smoke)) = config.runner.as_mut().map(|r| r.app_smoke.as_mut()) {
        f(smoke);
    }
    dag.setup_commands.iter_mut().for_each(&mut *f);
    if !dag.conventions.app_smoke.is_empty() {
        f(&mut dag.conventions.app_smoke);
    }
    for ticket in &mut dag.tickets {
        ticket.gate_commands.iter_mut().for_each(&mut *f);
    }
    if let Some(launch) = launch {
        f(&mut launch.stable.command);
        f(&mut launch.experimental.command);
    }
}

/// Run the preflight over everything that will be executed: rewrite what has a deterministic
/// substitute (and record it in `config.preflight`), and list what is missing. The caller saves
/// the changed files.
pub fn apply(
    config: &mut PrismConfig,
    dag: &mut TicketDag,
    launch: Option<&mut LaunchConfig>,
    path: &str,
) -> PreflightReport {
    let mut substitutions: Vec<Substitution> = Vec::new();
    let mut needed: Vec<(String, Vec<String>)> = Vec::new();
    for_each_command(config, dag, launch, &mut |command: &mut String| {
        if command.trim().is_empty() {
            return;
        }
        let (rewritten, used) = rewrite_command(command, path);
        for (from, to) in used {
            match substitutions
                .iter_mut()
                .find(|s| s.from == from && s.to == to)
            {
                Some(s) => s.commands += 1,
                None => substitutions.push(Substitution {
                    from,
                    to,
                    commands: 1,
                }),
            }
        }
        *command = rewritten;
        for program in programs_of(command) {
            if program_exists(&program, path) {
                continue;
            }
            let shown = crate::cmdspec::parse(command).1.trim().to_string();
            match needed.iter_mut().find(|(p, _)| *p == program) {
                Some((_, commands)) => {
                    if !commands.contains(&shown) && commands.len() < 3 {
                        commands.push(shown);
                    }
                }
                None => needed.push((program, vec![shown])),
            }
        }
    });
    let missing = needed
        .into_iter()
        .map(|(program, commands)| MissingProgram {
            install_hint: install_hint(dag, &program),
            program,
            commands,
        })
        .collect();
    let (text_rewrites, text_pairs) = rewrite_dag_text(dag, path);
    let mut recorded: Vec<(String, String, String)> = substitutions
        .iter()
        .map(|s| (s.from.clone(), s.to.clone(), s.describe()))
        .collect();
    for (from, to) in text_pairs {
        if !recorded.iter().any(|(f, t, _)| *f == from && *t == to) {
            let note = format!(
                "`{from}` is not on this computer's PATH but `{to}` is: ticket text now says `{to}`"
            );
            recorded.push((from, to, note));
        }
    }
    if !recorded.is_empty() {
        let record = config.preflight.get_or_insert_with(Default::default);
        for (from, to, note) in &recorded {
            let line = format!("{from} -> {to}: {note}");
            if !record
                .substitutions
                .iter()
                .any(|l| l.starts_with(&format!("{from} -> {to}:")))
            {
                record.substitutions.push(line);
            }
        }
    }
    PreflightReport {
        substitutions,
        missing,
        text_rewrites,
    }
}

/// The install hint of the plan's prerequisite that names `program` (what `prism doctor` shows).
fn install_hint(dag: &TicketDag, program: &str) -> String {
    let names = |text: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.')
            .any(|w| w.eq_ignore_ascii_case(program))
    };
    dag.prerequisites
        .iter()
        .find(|p| names(&p.name) || names(&p.check))
        .map(|p| p.install_hint.trim().to_string())
        .unwrap_or_default()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_path(tag: &str, programs: &[&str]) -> (std::path::PathBuf, String) {
        let dir =
            std::env::temp_dir().join(format!("prism-preflight-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for p in programs {
            let file = dir.join(p);
            std::fs::write(&file, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = dir.to_string_lossy().to_string();
        (dir, path)
    }

    #[test]
    fn programs_skip_assignments_shell_words_and_paths() {
        assert_eq!(
            programs_of("FOO=1 BAR=\"a b\" python -m unittest 2>&1 | tail -n 3; cd x && ./run.sh && npm test"),
            vec!["python", "tail", "npm"]
        );
        assert_eq!(programs_of("[timeout 30s] cargo test"), vec!["cargo"]);
        assert_eq!(programs_of("echo \"a && b\" ; make"), vec!["make"]);
    }

    #[test]
    fn python_becomes_python3_only_when_python_is_missing_and_python3_present() {
        let (dir, path) = fake_path("subst", &["python3", "pip3", "sh"]);
        let (new, used) = rewrite_command(
            "python -m unittest discover -s tests && pip install x",
            &path,
        );
        assert_eq!(
            new,
            "python3 -m unittest discover -s tests && pip3 install x"
        );
        assert_eq!(used.len(), 2);
        let (same, none) = rewrite_command("python3 -m unittest", &path);
        assert_eq!(same, "python3 -m unittest");
        assert!(none.is_empty());
        let (with_env, _) = rewrite_command("[timeout 60s] PYTHONPATH=. python app.py", &path);
        assert_eq!(with_env, "[timeout 60s] PYTHONPATH=. python3 app.py");
        let (both, path_both) = fake_path("both", &["python", "python3"]);
        assert_eq!(rewrite_command("python x.py", &path_both).0, "python x.py");
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(both);
    }

    fn sample_dag() -> TicketDag {
        serde_json::from_str(
            r#"{"project_id":"p","project_name":"P","architectural_layers":["a","b"],
            "output_layers":["b"],"tickets":[],
            "setup_commands":["python -m pip install -r requirements.txt","npm ci"],
            "prerequisites":[{"name":"Node.js","check":"node --version","install_hint":"Install Node.js from nodejs.org."}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn apply_rewrites_python_everywhere_records_it_and_lists_what_else_is_missing() {
        let (dir, path) = fake_path("apply", &["python3", "pip3", "sh", "tail"]);
        let mut config = crate::plan_gen::starter_config("claude", "p", "e");
        config.git.merge_gate_commands = vec!["python -m unittest discover -s tests".into()];
        let state = config
            .state_machines
            .implementation
            .states
            .iter_mut()
            .find(|s| s.is_merge_gate() && !s.required_commands.is_empty())
            .or(None);
        if let Some(state) = state {
            state.required_commands = vec![
                "python -m unittest 2>&1 | tail -n 5".into(),
                "npm run build".into(),
            ];
        }
        let mut dag = sample_dag();
        let report = apply(&mut config, &mut dag, None, &path);
        assert_eq!(
            config.git.merge_gate_commands,
            vec!["python3 -m unittest discover -s tests"]
        );
        assert_eq!(
            dag.setup_commands[0],
            "python3 -m pip install -r requirements.txt"
        );
        let python = report
            .substitutions
            .iter()
            .find(|s| s.from == "python" && s.to == "python3")
            .expect("python substitution");
        assert!(python.commands >= 2);
        let recorded = config.preflight.as_ref().unwrap();
        assert!(recorded
            .substitutions
            .iter()
            .any(|l| l.starts_with("python -> python3:")));
        let npm = report
            .missing
            .iter()
            .find(|m| m.program == "npm")
            .expect("npm is missing");
        assert!(npm.commands.iter().any(|c| c == "npm ci"));
        assert_eq!(
            report
                .missing
                .iter()
                .filter(|m| m.program == "python3")
                .count(),
            0
        );
        assert!(report
            .describe()
            .iter()
            .any(|l| l.contains("`npm` is not installed")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_program_gets_the_install_hint_of_the_matching_prerequisite() {
        let (dir, path) = fake_path("hint", &["sh"]);
        let mut config = crate::plan_gen::starter_config("claude", "p", "e");
        let mut dag = sample_dag();
        dag.setup_commands = vec!["node build.js".into()];
        let report = apply(&mut config, &mut dag, None, &path);
        let node = report.missing.iter().find(|m| m.program == "node").unwrap();
        assert_eq!(node.install_hint, "Install Node.js from nodejs.org.");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn text_rewrite_changes_commands_only_and_never_python3() {
        let (dir, path) = fake_path("text", &["python3", "pip3", "sh"]);
        let t = |s: &str| rewrite_text(s, &path).0;
        assert_eq!(
            t("Run `python -m unittest discover -s tests` and `python -m todo add x`."),
            "Run `python3 -m unittest discover -s tests` and `python3 -m todo add x`."
        );
        assert_eq!(
            t("- Gate: python -m unittest"),
            "- Gate: python3 -m unittest"
        );
        assert_eq!(
            t("python3 -m todo and python33 x"),
            "python3 -m todo and python33 x"
        );
        assert_eq!(
            t("run python app.py then pip install x"),
            "run python3 app.py then pip3 install x"
        );
        assert_eq!(
            t("written in Python with the pipeline; see python.org, python-dev, mypython -m x"),
            "written in Python with the pipeline; see python.org, python-dev, mypython -m x"
        );
        // Multi-byte text (from a real plan: `héllo wörld`) must not panic, and commands after it
        // are still rewritten.
        assert_eq!(
            t("Counting `héllo wörld` gives 2 words; run `python -m unittest` — naïve café ✓"),
            "Counting `héllo wörld` gives 2 words; run `python3 -m unittest` — naïve café ✓"
        );
        // Once rewritten, a second pass changes nothing.
        let once = t("`python -m todo`");
        assert_eq!(t(&once), once);
        let (both, path_both) = fake_path("text-both", &["python", "python3"]);
        assert_eq!(
            rewrite_text("`python -m todo`", &path_both).0,
            "`python -m todo`"
        );
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(both);
    }

    #[test]
    fn the_import_evidence_shape_is_rewritten_in_tickets_spec_and_launch_and_recorded_once() {
        let (dir, path) = fake_path("import", &["python3", "sh"]);
        let mut dag: TicketDag = serde_json::from_str(
            r#"{"project_id":"p","project_name":"todo-cli","architectural_layers":["a","b"],
            "output_layers":["b"],"project_summary":"CLI run as `python -m todo`.",
            "tickets":[{"id":"T01","title":"Harness for python -m todo","description":"Run `python -m unittest discover -s tests` and `python -m todo list`.",
            "status":"queued","depends_on":[],"layers_impacted":["a","b"],"implementation_state":"s",
            "model_assignment":{"model":"m","rationale":"r"},
            "acceptance_criteria":["`python -m unittest` passes","python3 -m todo list prints items"],
            "gate_commands":["python -m unittest discover -s tests"]}]}"#,
        )
        .unwrap();
        let mut config = crate::plan_gen::starter_config("claude", "p", "e");
        let mut launch: LaunchConfig = serde_json::from_str(
            r#"{"stable":{"command":"python","args":["-m","todo"],"cwd":".","description":"d"},
            "experimental":{"command":"python","args":["-m","todo"],"cwd":".","description":"d"}}"#,
        )
        .unwrap();
        let report = apply(&mut config, &mut dag, Some(&mut launch), &path);
        let t = &dag.tickets[0];
        assert_eq!(t.title, "Harness for python3 -m todo");
        assert_eq!(
            t.description,
            "Run `python3 -m unittest discover -s tests` and `python3 -m todo list`."
        );
        assert_eq!(
            t.acceptance_criteria,
            vec![
                "`python3 -m unittest` passes",
                "python3 -m todo list prints items"
            ]
        );
        assert_eq!(
            t.gate_commands,
            vec!["python3 -m unittest discover -s tests"]
        );
        assert_eq!(dag.project_summary, "CLI run as `python3 -m todo`.");
        assert_eq!(launch.stable.command, "python3");
        assert!(report.text_rewrites >= 4 && report.changed_files());
        // A second pass (run start) has nothing left to change and records nothing new.
        let again = apply(&mut config, &mut dag, Some(&mut launch), &path);
        assert!(again.is_clean());
        assert_eq!(
            config
                .preflight
                .as_ref()
                .unwrap()
                .substitutions
                .iter()
                .filter(|l| l.starts_with("python -> python3:"))
                .count(),
            1
        );
        // The spec files.
        let root = dir.join("ws");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(
            root.join("docs/PRD.md"),
            "run as `python -m todo`.\n- Gate: `python -m unittest discover -s tests`.\n",
        )
        .unwrap();
        std::fs::write(root.join("docs/PRISM-SPEC.md"), "(`python -m todo ...`)").unwrap();
        assert_eq!(rewrite_spec_files(&root, "docs/PRD.md", &path), 2);
        assert_eq!(
            std::fs::read_to_string(root.join("docs/PRD.md")).unwrap(),
            "run as `python3 -m todo`.\n- Gate: `python3 -m unittest discover -s tests`.\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("docs/PRISM-SPEC.md")).unwrap(),
            "(`python3 -m todo ...`)"
        );
        assert_eq!(rewrite_spec_files(&root, "docs/PRD.md", &path), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_is_rewritten_when_neither_spelling_exists() {
        let (dir, path) = fake_path("neither", &["sh"]);
        assert_eq!(rewrite_command("python x.py", &path).0, "python x.py");
        let _ = std::fs::remove_dir_all(dir);
    }
}
