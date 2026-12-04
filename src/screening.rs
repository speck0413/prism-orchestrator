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
    /// Wordings of a test or command timeout (vitest "Test timed out in", playwright "Timeout
    /// 30000ms exceeded", jest "Exceeded timeout of", cargo "has been running for over").
    pub timeout: Vec<String>,
    /// Wordings of a ticket whose description disagrees with its criteria or tests (a milestone
    /// reviewer's finding that goes to the planner, not to a person).
    pub contradiction: Vec<String>,
    pub negation: Vec<String>,
    /// Wordings of a harness's "out of usage" message (`usage_limit:` lines, one section per
    /// harness in the file): read in a failed run's stderr and JSON envelope.
    pub usage_limit: Vec<String>,
    /// The unmistakable wordings (`usage_limit_explicit:` lines), also read in the text of an
    /// agent that exited 0 without a signal.
    pub usage_limit_explicit: Vec<String>,
    /// Phrases in a reviewer's reason that say a test was weakened, skipped or removed
    /// (`weaken:` lines): a model-escalation trigger (see [`crate::escalation`]).
    pub weaken: Vec<String>,
    /// Phrases that declare stub or mock proof in place of the real thing (`stub:` lines):
    /// the same trigger, read in a reviewer's reason and an implementer's summary.
    pub stub: Vec<String>,
    /// Substrings of a path that mark it as a test file (`testpath:` lines).
    pub testpath: Vec<String>,
    /// Words that mark a sentence as being about work that was already there (old, retained
    /// tests): such a sentence is not scanned for deviations.
    pub legacy: Vec<String>,
    /// Section headings (`deviations:`) after which an implementer declares its deviations; when
    /// one is present only the text after it is scanned.
    pub heading: Vec<String>,
}

/// Who wrote the signal being screened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    /// An implementer (or any agent that does new work): its `advance` is scanned for
    /// deviations, but only the part describing its new work.
    Implementer,
    /// A reviewer (QA, high-stakes): its `advance` is never scanned for deviations.
    Reviewer,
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

    /// The markers of the workspace set by `prompts::with_root` (the factory ones outside it).
    pub fn scoped() -> Self {
        Self::parse(&crate::prompts::text_scoped(MARKERS_NAME))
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
                "timeout" => out.timeout.push(phrase),
                "contradiction" => out.contradiction.push(phrase),
                "negation" => out.negation.push(phrase),
                "usage_limit" => out.usage_limit.push(phrase),
                "usage_limit_explicit" => {
                    out.usage_limit.push(phrase.clone());
                    out.usage_limit_explicit.push(phrase);
                }
                "weaken" => out.weaken.push(phrase),
                "stub" => out.stub.push(phrase),
                "testpath" => out.testpath.push(phrase),
                "legacy" => out.legacy.push(phrase),
                "heading" => out.heading.push(phrase),
                _ => {}
            }
        }
        out
    }

    /// True when `text` says a ticket's description and its criteria or tests contradict each
    /// other (a `contradiction` phrase).
    pub fn is_contradiction(&self, text: &str) -> bool {
        let lower = text.to_lowercase();
        self.contradiction
            .iter()
            .any(|p| lower.contains(p.as_str()))
    }

    /// The first deviation phrase in `text` that is not negated ("no deviation").
    pub fn find_deviation(&self, text: &str) -> Option<String> {
        self.find(&self.deviation, text, true)
    }

    /// The part of an implementer's `text` that describes its NEW work: the text after a
    /// `heading` line when one exists (`Deviations: ...`), else every sentence that does not
    /// contain a `legacy` word (existing, retained, old ...). See `deviation-markers.md`.
    pub fn new_work_text(&self, text: &str) -> String {
        let lower = text.to_lowercase();
        let mut earliest: Option<usize> = None;
        for h in &self.heading {
            let mut from = 0;
            while let Some(at) = lower[from..].find(h.as_str()) {
                let start = from + at;
                let line_start = lower[..start].rfind('\n').map_or(0, |i| i + 1);
                let before = lower[line_start..start].trim_start_matches(|c: char| {
                    c.is_whitespace() || matches!(c, '-' | '*' | '#' | '>')
                });
                if before.is_empty() {
                    earliest = Some(earliest.map_or(start + h.len(), |e| e.min(start + h.len())));
                    break;
                }
                from = start + h.len();
            }
        }
        if let Some(at) = earliest {
            // `text` and `lower` may differ in byte length for exotic case folds; fall back.
            return text.get(at..).unwrap_or(text).to_string();
        }
        let mut kept: Vec<&str> = Vec::new();
        for line in text.lines() {
            for sentence in line.split(". ") {
                let l = sentence.to_lowercase();
                let words: Vec<&str> = l
                    .split(|c: char| !(c.is_alphanumeric() || c == '-'))
                    .collect();
                let legacy = self.legacy.iter().any(|w| {
                    if w.contains(' ') {
                        l.contains(w.as_str())
                    } else {
                        words.contains(&w.as_str())
                    }
                });
                if !legacy {
                    kept.push(sentence);
                }
            }
        }
        kept.join(". ")
    }

    /// The first environment phrase in `text`.
    pub fn find_environment(&self, text: &str) -> Option<String> {
        self.find(&self.environment, text, false)
    }

    /// The first `weaken:` phrase in `text` that is not negated ("no weakened tests").
    pub fn find_weaken(&self, text: &str) -> Option<String> {
        self.find(&self.weaken, text, true)
    }

    /// The first `stub:` phrase in `text` that is not negated ("no stubs").
    pub fn find_stub(&self, text: &str) -> Option<String> {
        self.find(&self.stub, text, true)
    }

    /// The first host-failure signature in a gate's output.
    pub fn find_host_error(&self, text: &str) -> Option<String> {
        self.find(&self.host_error, text, false)
    }

    /// The first owner-only host-fault signature in a gate's output.
    pub fn find_host_fatal(&self, text: &str) -> Option<String> {
        self.find(&self.host_fatal, text, false)
    }

    /// The first timeout wording in a failing command's output.
    pub fn find_timeout(&self, text: &str) -> Option<String> {
        self.find(&self.timeout, text, false)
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
///
/// Explicit signals are never reclassified from free text: an `escalate_to_planning` always
/// goes to the planner, a `blocked` that names a `kind` is routed by that kind only. Deviation
/// phrases apply to an implementer's `advance` and only to the part describing its new work;
/// a reviewer's `advance` is never scanned for them.
pub fn screen(markers: &Markers, signal: &AgentSignal, author: Author) -> Screen {
    match signal {
        AgentSignal::Advance { summary, .. } => {
            if author == Author::Reviewer {
                return Screen::Pass;
            }
            let text = markers.new_work_text(&joined(summary, signal.notes()));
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
            if kind.as_deref().is_some_and(|k| !k.trim().is_empty()) {
                return Screen::Pass;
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
        AgentSignal::EscalateToPlanning { .. } => Screen::Pass,
        AgentSignal::Regress { .. } => Screen::Pass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scr(m: &Markers, s: &AgentSignal) -> Screen {
        screen(m, s, Author::Implementer)
    }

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
            same_failure_as_last: false,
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
            scr(
                &m,
                &advance("Deviation: ticket asked for tauri-driver, but...")
            ),
            Screen::Deviation { .. }
        ));
        assert_eq!(
            scr(&m, &advance("All good, no deviation from the ticket")),
            Screen::Pass
        );
        assert!(matches!(
            scr(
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
            scr(
                &m,
                &advance("done; the UI tests still use the IPC stand-in")
            ),
            Screen::Deviation { .. }
        ));
        assert_eq!(
            scr(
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
        assert_eq!(scr(&m, &decision), Screen::Decision);
    }

    #[test]
    fn environment_wins_over_deviation_and_blocked_kind_is_honoured() {
        let m = markers();
        assert!(matches!(
            scr(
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
        assert!(matches!(scr(&m, &blocked), Screen::Environment { .. }));
    }

    #[test]
    fn phrase_markers_never_override_explicit_signals_or_reviewers() {
        let m = markers();
        // T118: Haiku's explicit escalate_to_planning mentioning "on this machine".
        let esc = AgentSignal::EscalateToPlanning {
            target_planning_state: "spec_prd".into(),
            reason: "scope: the fix needs lib.rs registration; not testable on this machine alone"
                .into(),
            notes: None,
        };
        assert_eq!(scr(&m, &esc), Screen::Pass);
        // A blocked with a kind of its own is routed by that kind.
        let blocked = AgentSignal::Blocked {
            reason: "scope too narrow, hangs on this machine".into(),
            notes: None,
            kind: Some("scope".into()),
        };
        assert_eq!(scr(&m, &blocked), Screen::Pass);
        // T115: QA's approval mentions retained stand-in tests.
        let qa = advance("approved; old stand-in specs for other criteria are retained");
        assert_eq!(screen(&m, &qa, Author::Reviewer), Screen::Pass);
        assert_eq!(
            screen(&m, &advance("workaround for the picker"), Author::Reviewer),
            Screen::Pass
        );
    }

    #[test]
    fn an_implementer_is_scanned_only_for_its_new_work() {
        let m = markers();
        // Retained / pre-existing tests are not new work.
        assert_eq!(
            scr(
                &m,
                &advance("Added the field. The existing stand-in specs from earlier tickets are retained.")
            ),
            Screen::Pass
        );
        // A new stand-in is.
        assert!(matches!(
            scr(
                &m,
                &advance("Added the field. Used a stand-in for the picker.")
            ),
            Screen::Deviation { .. }
        ));
        // With a deviations section only that section counts.
        assert_eq!(
            scr(
                &m,
                &advance("Used a stand-in in the summary text.\nDeviations: none")
            ),
            Screen::Pass
        );
        assert!(matches!(
            scr(&m, &advance("Done.\nDeviations: used a stand-in for OCR")),
            Screen::Deviation { .. }
        ));
    }
}
