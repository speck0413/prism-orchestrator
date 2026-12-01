//! Deterministic screening of an agent's signal for declared deviations and environment
//! problems.
//!
//! The phrases PRISM looks for are data in `.prism/prompts/shared/deviation-markers.md`
//! (`kind: phrase` lines, editable); no phrase is written in Rust. What is said about a finding
//! lives in `reasons/*.md`.

use std::path::Path;

use crate::state_machine::AgentSignal;

/// Workspace-relative marker file (a prompt template, so it is populated and upgraded like one).
pub const MARKERS_NAME: &str = "shared/deviation-markers";

/// Escalation kind of an `advance` that declared a deviation from its ticket.
pub const KIND_DECLARED_DEVIATION: &str = "declared_deviation";

/// Escalation kind of a problem with the machine; goes to a person, never to the planner.
pub const KIND_ENVIRONMENT_BLOCKER: &str = "environment_blocker";

/// Escalation kind of a blocker that needs a choice the ticket does not settle (a library, an
/// approach): one planner pass at most, then a person.
pub const KIND_DECISION: &str = "decision";

/// The phrases of `deviation-markers.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Markers {
    pub deviation: Vec<String>,
    pub environment: Vec<String>,
    /// Signatures of host failures in a gate's output (a file-watch limit, a crashed GPU
    /// process): such a failure is the machine's, whatever the ticket changed.
    pub host_error: Vec<String>,
    /// Host faults only the machine's owner can fix (no disk space, no display): straight to a
    /// person, no planner pass.
    pub host_fatal: Vec<String>,
    pub negation: Vec<String>,
}

impl Markers {
    /// The marker file of `workspace_root` (written from the factory default when missing).
    pub fn load(workspace_root: &Path) -> Self {
        let text = crate::prompts::read_file(
            workspace_root,
            &format!("{}/{MARKERS_NAME}.md", crate::prompts::PROMPTS_REL_DIR),
        )
        .unwrap_or_default();
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Self {
        let mut out = Markers::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((kind, phrase)) = line.split_once(':') else {
                continue;
            };
            let phrase = phrase.trim().to_lowercase();
            if phrase.is_empty() {
                continue;
            }
            match kind.trim() {
                "deviation" => out.deviation.push(phrase),
                "environment" => out.environment.push(phrase),
                "host_error" => out.host_error.push(phrase),
                "host_fatal" => out.host_fatal.push(phrase),
                "negation" => out.negation.push(phrase),
                _ => {}
            }
        }
        out
    }

    /// The first deviation phrase in `text` that is not negated ("no deviation").
    pub fn find_deviation(&self, text: &str) -> Option<String> {
        self.find(&self.deviation, text, true)
    }

    /// The first environment phrase in `text`.
    pub fn find_environment(&self, text: &str) -> Option<String> {
        self.find(&self.environment, text, false)
    }

    /// The first host-failure signature in a gate's output.
    pub fn find_host_error(&self, text: &str) -> Option<String> {
        self.find(&self.host_error, text, false)
    }

    /// The first owner-only host-fault signature in a gate's output.
    pub fn find_host_fatal(&self, text: &str) -> Option<String> {
        self.find(&self.host_fatal, text, false)
    }

    fn find(&self, phrases: &[String], text: &str, honour_negation: bool) -> Option<String> {
        let lower = text.to_lowercase();
        for phrase in phrases {
            let mut from = 0;
            while let Some(at) = lower[from..].find(phrase.as_str()) {
                let start = from + at;
                if !(honour_negation && self.negated(&lower[..start])) {
                    return Some(phrase.clone());
                }
                from = start + phrase.len();
            }
        }
        None
    }

    /// Whether the word right before a match is a negation ("no", "without").
    fn negated(&self, before: &str) -> bool {
        let word: String = before
            .trim_end()
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        !word.is_empty() && self.negation.iter().any(|n| n == &word)
    }
}

/// What screening found in a signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// Nothing to do.
    Pass,
    /// An `advance` declared a deviation: it becomes an `escalate_to_planning` of kind
    /// `declared_deviation`. `text` is what the agent wrote (summary and notes).
    Deviation { marker: String, text: String },
    /// The machine is the problem: the ticket goes to a person as `environment_blocker`.
    /// `reason` is what the agent wrote; `marker` what matched (or `kind: environment`).
    /// `from_advance` when an `advance` is to be turned into an escalation.
    Environment {
        marker: String,
        reason: String,
        from_advance: bool,
    },
    /// A `blocked` of kind `decision`: a choice a person must make (the planner gets one pass).
    Decision,
}

fn joined(first: &str, notes: Option<&str>) -> String {
    match notes {
        Some(n) => format!("{first}\n{n}"),
        None => first.to_string(),
    }
}

/// Screen the signal of an agent step.
pub fn screen(markers: &Markers, signal: &AgentSignal) -> Screen {
    match signal {
        AgentSignal::Advance { summary, .. } => {
            let text = joined(summary, signal.notes());
            match markers.find_deviation(&text) {
                Some(marker) => match markers.find_environment(&text) {
                    Some(env) => Screen::Environment {
                        marker: env,
                        reason: text,
                        from_advance: true,
                    },
                    None => Screen::Deviation { marker, text },
                },
                None => Screen::Pass,
            }
        }
        AgentSignal::Blocked { reason, kind, .. } => {
            if kind
                .as_deref()
                .is_some_and(|k| k.trim().eq_ignore_ascii_case("environment"))
            {
                return Screen::Environment {
                    marker: "kind: environment".into(),
                    reason: reason.clone(),
                    from_advance: false,
                };
            }
            if kind
                .as_deref()
                .is_some_and(|k| k.trim().eq_ignore_ascii_case("decision"))
            {
                return Screen::Decision;
            }
            match markers.find_environment(&joined(reason, signal.notes())) {
                Some(marker) => Screen::Environment {
                    marker,
                    reason: reason.clone(),
                    from_advance: false,
                },
                None => Screen::Pass,
            }
        }
        AgentSignal::EscalateToPlanning { reason, .. } => {
            match markers.find_environment(&joined(reason, signal.notes())) {
                Some(marker) => Screen::Environment {
                    marker,
                    reason: reason.clone(),
                    from_advance: false,
                },
                None => Screen::Pass,
            }
        }
        AgentSignal::Regress { .. } => Screen::Pass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markers() -> Markers {
        Markers::parse(include_str!(
            "../.prism/prompts/shared/deviation-markers.md"
        ))
    }

    fn advance(summary: &str) -> AgentSignal {
        AgentSignal::Advance {
            target_state: None,
            summary: summary.into(),
            notes: None,
            setup_commands_add: Vec::new(),
        }
    }

    #[test]
    fn factory_markers_load_from_the_markdown_file() {
        let m = markers();
        assert!(m.deviation.contains(&"instead of".to_string()));
        assert!(m.environment.contains(&"permission denied".to_string()));
        assert!(m.negation.contains(&"no".to_string()));
    }

    #[test]
    fn a_declared_deviation_is_found_and_a_negated_one_is_not() {
        let m = markers();
        assert!(matches!(
            screen(
                &m,
                &advance("Deviation: ticket asked for tauri-driver, but...")
            ),
            Screen::Deviation { .. }
        ));
        assert_eq!(
            screen(&m, &advance("All good, no deviation from the ticket")),
            Screen::Pass
        );
        assert!(matches!(
            screen(
                &m,
                &advance("used headless chrome instead of the real window")
            ),
            Screen::Deviation { .. }
        ));
    }

    #[test]
    fn an_advance_that_discloses_a_gap_is_not_approved_and_host_errors_and_decisions_are_found() {
        let m = markers();
        assert!(matches!(
            screen(
                &m,
                &advance("done; the UI tests still use the IPC stand-in")
            ),
            Screen::Deviation { .. }
        ));
        assert_eq!(
            screen(
                &m,
                &advance("no stand-in left: the e2e drives the real app")
            ),
            Screen::Pass
        );
        assert_eq!(
            m.find_host_error("Error: EMFILE: too many open files, watch")
                .as_deref(),
            Some("emfile")
        );
        assert!(m
            .find_host_error("GPU process exited unexpectedly: exit_code=5")
            .is_some());
        assert!(m
            .find_host_error("assertion failed: left == right")
            .is_none());
        let decision = AgentSignal::Blocked {
            reason: "1. a\n2. b".into(),
            notes: None,
            kind: Some("Decision".into()),
        };
        assert_eq!(screen(&m, &decision), Screen::Decision);
    }

    #[test]
    fn environment_wins_over_deviation_and_blocked_kind_is_honoured() {
        let m = markers();
        assert!(matches!(
            screen(
                &m,
                &advance("tauri-driver hangs on this machine, used a fake")
            ),
            Screen::Environment {
                from_advance: true,
                ..
            }
        ));
        let blocked = AgentSignal::Blocked {
            reason: "needs a thing".into(),
            notes: None,
            kind: Some("environment".into()),
        };
        assert!(matches!(screen(&m, &blocked), Screen::Environment { .. }));
    }
}
