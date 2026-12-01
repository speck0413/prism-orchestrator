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

/// The phrases of `deviation-markers.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Markers {
    pub deviation: Vec<String>,
    pub environment: Vec<String>,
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
