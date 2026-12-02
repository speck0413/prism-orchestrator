//! What a person decides during planning, and what PRISM keeps of it.
//!
//! Three small helpers for people who are not specialists (small models and novices perform, they
//! do not choose between many options, so every suggestion is a short list with a "none of these"):
//!
//! - "How we'll know it works": at most 5 plain checks the planner proposes ([`ProposedCheck`]);
//!   the person confirms, edits or adds their own, and may keep a check for the final walkthrough
//!   (`user_will_verify`). Kept as [`SpecCheck`]s tagged with their [`CheckSource`].
//! - "What should happen when...?": at most 3 [`EdgeQuestion`]s with 2 or 3 answer chips each;
//!   answers are [`EdgeDecision`]s and become acceptance criteria.
//! - Concrete rewrites of vague answers: [`VagueWords`] pre-filters (a TOML word list, editable in
//!   `.prism/plan/vague-words.toml`), the model writes the rewrites.
//!
//! The wording the planner sees lives in `.prism/prompts/plan/*.md`; this module only holds data and
//! validates what comes back.

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_QUESTIONS: usize = 3;
pub const MAX_CHECKS: usize = 5;
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 3;
pub const MAX_REWRITES_PER_ANSWER: usize = 2;
pub const MAX_REWRITES_PER_SESSION: usize = 3;

/// Workspace-relative path of the pre-filter's word list.
pub const VAGUE_WORDS_REL: &str = ".prism/plan/vague-words.toml";
const VAGUE_WORDS_BUILTIN: &str = include_str!("../.prism/plan/vague-words.toml");

/// Workspace-relative path of what was decided (checks, decisions, clarifications).
pub const SPEC_RECORD_REL: &str = ".prism/spec-record.json";

/// Who stands behind a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckSource {
    /// A person confirmed, edited or wrote it.
    UserConfirmed,
    /// The planner proposed it and nobody changed it.
    AgentProposed,
}

/// A spec-level acceptance criterion in plain language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecCheck {
    pub text: String,
    pub source: CheckSource,
    /// The person will check this one themselves in the final walkthrough.
    #[serde(default)]
    pub user_will_verify: bool,
}

/// A check as the planner proposes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedCheck {
    pub text: String,
    /// One line: why this check matters.
    #[serde(default)]
    pub why: String,
}

/// A "What should happen when...?" question with 2 or 3 answers; the first is the planner's pick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeQuestion {
    pub question: String,
    #[serde(default)]
    pub why: String,
    pub options: Vec<String>,
}

/// What the planner proposed for the person to look at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposals {
    #[serde(default)]
    pub checks: Vec<ProposedCheck>,
    #[serde(default)]
    pub questions: Vec<EdgeQuestion>,
}

/// One answered question of the spec section "Decisions and edge cases".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeDecision {
    pub question: String,
    pub choice: String,
    /// True when a person picked or wrote the answer; false when PRISM took the planner's pick
    /// because nobody was asked.
    pub user_decided: bool,
    /// Who decided when it was not the person at the cards (`prism (recommended)` for a decision
    /// PRISM applied itself during a run).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub decided_by: String,
}

/// A vague answer and the sharper words the person chose for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clarification {
    /// Which answer (`target_user`, `core_workflows`, `constraints`).
    pub field: String,
    pub original: String,
    pub chosen: String,
}

/// What the person confirmed on the cards.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanDecisions {
    #[serde(default)]
    pub checks: Vec<SpecCheck>,
    #[serde(default)]
    pub decisions: Vec<EdgeDecision>,
}

/// Everything kept next to the plan (`.prism/spec-record.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecRecord {
    #[serde(default)]
    pub checks: Vec<SpecCheck>,
    #[serde(default)]
    pub decisions: Vec<EdgeDecision>,
    #[serde(default)]
    pub clarifications: Vec<Clarification>,
}

impl SpecRecord {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty() && self.decisions.is_empty() && self.clarifications.is_empty()
    }

    /// The saved record of a workspace; missing or unreadable is empty.
    pub fn load(workspace: &Path) -> Self {
        std::fs::read_to_string(workspace.join(SPEC_RECORD_REL))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, workspace: &Path) -> std::io::Result<()> {
        let path = workspace.join(SPEC_RECORD_REL);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, format!("{json}\n"))
    }

    /// Checks the person keeps for the final walkthrough.
    pub fn checks_for_person(&self) -> Vec<&SpecCheck> {
        self.checks.iter().filter(|c| c.user_will_verify).collect()
    }
}

fn clean_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_of(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .map(clean_text)
        .unwrap_or_default()
}

impl Proposals {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty() && self.questions.is_empty()
    }

    /// Read the planner's `verification_checks` and `edge_case_questions` and keep what is
    /// usable: at most 5 checks, at most 3 questions with 2 or 3 distinct answers each (a third
    /// answer beyond that is dropped, a question with fewer than 2 is dropped). Anything the
    /// planner left out or got wrong is simply absent: the plan goes on without it.
    pub fn from_planner(checks: &serde_json::Value, questions: &serde_json::Value) -> Proposals {
        let mut out = Proposals::default();
        for item in checks.as_array().into_iter().flatten() {
            let (text, why) = match item {
                serde_json::Value::String(s) => (clean_text(s), String::new()),
                other => (text_of(other, "text"), text_of(other, "why")),
            };
            if text.is_empty()
                || out
                    .checks
                    .iter()
                    .any(|c| c.text.eq_ignore_ascii_case(&text))
            {
                continue;
            }
            out.checks.push(ProposedCheck { text, why });
            if out.checks.len() == MAX_CHECKS {
                break;
            }
        }
        for item in questions.as_array().into_iter().flatten() {
            let question = text_of(item, "question");
            let mut options: Vec<String> = Vec::new();
            for option in item
                .get("options")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
            {
                let option = clean_text(option);
                if !option.is_empty() && !options.iter().any(|o| o.eq_ignore_ascii_case(&option)) {
                    options.push(option);
                }
            }
            options.truncate(MAX_OPTIONS);
            if question.is_empty()
                || options.len() < MIN_OPTIONS
                || out
                    .questions
                    .iter()
                    .any(|q| q.question.eq_ignore_ascii_case(&question))
            {
                continue;
            }
            out.questions.push(EdgeQuestion {
                question,
                why: text_of(item, "why"),
                options,
            });
            if out.questions.len() == MAX_QUESTIONS {
                break;
            }
        }
        out
    }

    /// What happens when nobody is asked (the non-interactive path): every proposed check as an
    /// agent-proposed one, every question answered with the planner's pick and marked as not
    /// decided by a person.
    pub fn defaults(&self) -> PlanDecisions {
        PlanDecisions {
            checks: self
                .checks
                .iter()
                .map(|c| SpecCheck {
                    text: c.text.clone(),
                    source: CheckSource::AgentProposed,
                    user_will_verify: false,
                })
                .collect(),
            decisions: self
                .questions
                .iter()
                .filter_map(|q| {
                    Some(EdgeDecision {
                        question: q.question.clone(),
                        choice: q.options.first()?.clone(),
                        user_decided: false,
                        decided_by: String::new(),
                    })
                })
                .collect(),
        }
    }
}

/// Put one decision made during a run into the spec record and the specification's section
/// "Decisions and edge cases" (a decision with the same question is replaced).
pub fn record_runtime_decision(
    workspace: &Path,
    spec_path: &str,
    decision: EdgeDecision,
) -> std::io::Result<()> {
    let mut record = SpecRecord::load(workspace);
    match record
        .decisions
        .iter_mut()
        .find(|d| d.question.eq_ignore_ascii_case(&decision.question))
    {
        Some(existing) => *existing = decision,
        None => record.decisions.push(decision),
    }
    record.save(workspace)?;
    let spec_path = spec_path.trim();
    if !spec_path.is_empty() {
        let path = workspace.join(spec_path);
        if let Ok(spec) = std::fs::read_to_string(&path) {
            let updated = crate::plan_gen::spec_with_decision_section(workspace, &spec, &record);
            crate::fs_util::atomic_write(&path, updated.as_bytes())?;
        }
    }
    Ok(())
}

impl PlanDecisions {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty() && self.decisions.is_empty()
    }

    /// Trim, drop empty or repeated entries and keep at most 5 checks and 3 decisions.
    pub fn normalized(&self) -> PlanDecisions {
        let mut out = PlanDecisions::default();
        for check in &self.checks {
            let text = clean_text(&check.text);
            if text.is_empty()
                || out
                    .checks
                    .iter()
                    .any(|c| c.text.eq_ignore_ascii_case(&text))
            {
                continue;
            }
            out.checks.push(SpecCheck {
                text,
                source: check.source,
                user_will_verify: check.user_will_verify,
            });
        }
        out.checks.truncate(MAX_CHECKS);
        for decision in &self.decisions {
            let question = clean_text(&decision.question);
            let choice = clean_text(&decision.choice);
            if question.is_empty()
                || choice.is_empty()
                || out
                    .decisions
                    .iter()
                    .any(|d| d.question.eq_ignore_ascii_case(&question))
            {
                continue;
            }
            out.decisions.push(EdgeDecision {
                question,
                choice,
                user_decided: decision.user_decided,
                decided_by: decision.decided_by.clone(),
            });
        }
        out.decisions.truncate(MAX_QUESTIONS);
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Vague answers
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
struct VagueSection {
    #[serde(default)]
    words: Vec<String>,
    #[serde(default)]
    phrases: Vec<String>,
    #[serde(default)]
    like_exempt_before: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct MarkerSection {
    #[serde(default)]
    markers: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct VagueFile {
    #[serde(default)]
    vague: VagueSection,
    #[serde(default)]
    measurable: MarkerSection,
    #[serde(default)]
    edge_case: MarkerSection,
}

/// The word list that decides whether an answer is worth a rewrite.
#[derive(Debug, Clone)]
pub struct VagueWords {
    file: VagueFile,
}

/// One discovery answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VagueAnswer {
    pub field: String,
    pub text: String,
}

/// Up to two sharper versions of one vague answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewriteSuggestion {
    pub field: String,
    pub original: String,
    /// The vague terms PRISM found.
    #[serde(default)]
    pub vague_terms: Vec<String>,
    pub rewrites: Vec<String>,
    #[serde(default)]
    pub why: String,
}

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-' || c == '%'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// `needle` (one or more words) occurs in `words` as whole words.
fn contains_phrase(words: &[String], needle: &str) -> bool {
    let wanted = words_of(needle);
    !wanted.is_empty() && words.windows(wanted.len()).any(|w| w == wanted.as_slice())
}

impl VagueWords {
    /// The workspace's file, else (missing or unreadable) the built-in list.
    pub fn load(workspace: &Path) -> Self {
        std::fs::read_to_string(workspace.join(VAGUE_WORDS_REL))
            .ok()
            .and_then(|text| Self::parse(&text).ok())
            .unwrap_or_else(|| Self::parse(VAGUE_WORDS_BUILTIN).expect("built-in vague words"))
    }

    pub fn parse(toml_text: &str) -> Result<Self, String> {
        toml::from_str::<VagueFile>(toml_text)
            .map(|file| Self { file })
            .map_err(|e| e.to_string())
    }

    /// The vague terms of `text`, or none when the answer is fine: it has no vague term, or it
    /// already says something measurable (a number or a marker such as "under" or "at least") or
    /// names a situation to handle ("when the...", "if a...").
    pub fn find(&self, text: &str) -> Vec<String> {
        let words = words_of(text);
        if words.is_empty() {
            return Vec::new();
        }
        let measurable = text.chars().any(|c| c.is_ascii_digit())
            || self
                .file
                .measurable
                .markers
                .iter()
                .any(|m| contains_phrase(&words, m) || (m == "%" && text.contains('%')));
        let edge = self
            .file
            .edge_case
            .markers
            .iter()
            .any(|m| contains_phrase(&words, m));
        if measurable || edge {
            return Vec::new();
        }
        let mut found: Vec<String> = Vec::new();
        let mut add = |term: String| {
            if !found.contains(&term) {
                found.push(term);
            }
        };
        for word in &self.file.vague.words {
            if contains_phrase(&words, word) {
                add(word.to_lowercase());
            }
        }
        for phrase in &self.file.vague.phrases {
            if contains_phrase(&words, phrase) {
                add(phrase.to_lowercase());
            }
        }
        // "like <something>": a comparison, unless it is "I'd like", "would like", "to like".
        for (idx, word) in words.iter().enumerate() {
            if word == "like" && idx + 1 < words.len() {
                let exempt = idx > 0
                    && self
                        .file
                        .vague
                        .like_exempt_before
                        .iter()
                        .any(|e| e.eq_ignore_ascii_case(&words[idx - 1]));
                if !exempt {
                    add(format!("like {}", words[idx + 1]));
                }
            }
        }
        found
    }

    /// The answers worth a rewrite, in order, at most `room` of them.
    pub fn vague_answers(
        &self,
        answers: &[VagueAnswer],
        room: usize,
    ) -> Vec<(VagueAnswer, Vec<String>)> {
        answers
            .iter()
            .filter_map(|a| {
                let terms = self.find(&a.text);
                (!terms.is_empty()).then(|| (a.clone(), terms))
            })
            .take(room)
            .collect()
    }
}

/// Read the planner's rewrites for `asked` (the answers sent): at most 2 distinct rewrites per
/// answer, none equal to the original; an answer the planner did not return is dropped.
pub fn parse_rewrites(
    value: &serde_json::Value,
    asked: &[(VagueAnswer, Vec<String>)],
) -> Vec<RewriteSuggestion> {
    let mut out = Vec::new();
    for item in value.as_array().into_iter().flatten() {
        let field = text_of(item, "field");
        let Some((answer, terms)) = asked.iter().find(|(a, _)| a.field == field) else {
            continue;
        };
        if out.iter().any(|s: &RewriteSuggestion| s.field == field) {
            continue;
        }
        let mut rewrites: Vec<String> = Vec::new();
        for text in item
            .get("rewrites")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            let text = clean_text(text);
            if !text.is_empty()
                && !text.eq_ignore_ascii_case(clean_text(&answer.text).as_str())
                && !rewrites.iter().any(|r| r.eq_ignore_ascii_case(&text))
            {
                rewrites.push(text);
            }
        }
        rewrites.truncate(MAX_REWRITES_PER_ANSWER);
        if rewrites.is_empty() {
            continue;
        }
        out.push(RewriteSuggestion {
            field,
            original: answer.text.trim().to_string(),
            vague_terms: terms.clone(),
            rewrites,
            why: text_of(item, "why"),
        });
    }
    out
}

/// Write the factory word list to the workspace when the file is missing (new projects).
pub fn ensure_vague_words_file(workspace: &Path) {
    let path = workspace.join(VAGUE_WORDS_REL);
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, VAGUE_WORDS_BUILTIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn proposals_are_capped_and_each_question_needs_two_to_three_answers() {
        let checks = json!([
            {"text": "one", "why": "a"}, "two", {"text": "three"}, {"text": "four"},
            {"text": "five"}, {"text": "six"}, {"text": "ONE"}, {"text": ""}
        ]);
        let questions = json!([
            {"question": "q1?", "options": ["a", "b", "c", "d"]},
            {"question": "q2?", "options": ["only one"]},
            {"question": "q3?", "options": ["x", "x"]},
            {"question": "q4?", "options": ["x", "y"]},
            {"question": "q5?", "options": ["x", "y"]},
            {"question": "q6?", "options": ["x", "y"]}
        ]);
        let p = Proposals::from_planner(&checks, &questions);
        assert_eq!(
            p.checks.len(),
            5,
            "at most five checks, repeats and blanks dropped"
        );
        assert_eq!(p.checks[1].text, "two");
        assert_eq!(p.questions.len(), 3, "at most three questions");
        assert_eq!(
            p.questions[0].options,
            ["a", "b", "c"],
            "a fourth answer is dropped"
        );
        assert_eq!(
            p.questions[1].question, "q4?",
            "too few distinct answers drops a question"
        );
    }

    #[test]
    fn a_model_that_omits_the_proposals_gives_empty_ones() {
        let p = Proposals::from_planner(&serde_json::Value::Null, &json!("nonsense"));
        assert!(p.is_empty());
        assert!(p.defaults().is_empty());
    }

    #[test]
    fn defaults_are_agent_proposed_and_take_the_planners_pick_without_a_person() {
        let p = Proposals::from_planner(
            &json!([{"text": "Open a file"}]),
            &json!([{"question": "What happens when the file is locked?", "options": ["ask for the password", "refuse"]}]),
        );
        let d = p.defaults();
        assert_eq!(d.checks[0].source, CheckSource::AgentProposed);
        assert!(!d.checks[0].user_will_verify);
        assert_eq!(d.decisions[0].choice, "ask for the password");
        assert!(!d.decisions[0].user_decided);
    }

    #[test]
    fn checks_serialise_with_the_documented_source_words() {
        let check = SpecCheck {
            text: "t".into(),
            source: CheckSource::UserConfirmed,
            user_will_verify: true,
        };
        let json = serde_json::to_value(&check).unwrap();
        assert_eq!(json["source"], "user-confirmed");
        assert_eq!(json["user_will_verify"], true);
        let old: SpecCheck =
            serde_json::from_value(json!({"text": "x", "source": "agent-proposed"})).unwrap();
        assert!(!old.user_will_verify);
    }

    #[test]
    fn normalizing_trims_dedupes_and_caps() {
        let mut d = PlanDecisions::default();
        for i in 0..7 {
            d.checks.push(SpecCheck {
                text: format!("  check   {i} "),
                source: CheckSource::UserConfirmed,
                user_will_verify: false,
            });
        }
        d.checks.push(SpecCheck {
            text: "CHECK 0".into(),
            source: CheckSource::AgentProposed,
            user_will_verify: false,
        });
        d.decisions.push(EdgeDecision {
            question: "q".into(),
            choice: " ".into(),
            user_decided: true,
            ..Default::default()
        });
        let n = d.normalized();
        assert_eq!(n.checks.len(), 5);
        assert_eq!(n.checks[0].text, "check 0");
        assert!(
            n.decisions.is_empty(),
            "an answer without a choice is not a decision"
        );
    }

    #[test]
    fn the_prefilter_flags_vague_words_and_comparisons() {
        let words = VagueWords::parse(VAGUE_WORDS_BUILTIN).unwrap();
        assert_eq!(words.find("It should be fast and easy"), ["fast", "easy"]);
        assert_eq!(words.find("A modern look"), ["modern"]);
        assert!(words
            .find("Works like Notion")
            .contains(&"works like".to_string()));
        assert!(words
            .find("an editor like Photoshop")
            .contains(&"like photoshop".to_string()));
        assert!(words
            .find("An Adobe Acrobat Pro alternative to the paid one")
            .contains(&"alternative to".to_string()));
        // Whole words only.
        assert!(words.find("The breakfast menu").is_empty());
    }

    #[test]
    fn the_prefilter_leaves_measurable_and_edge_case_answers_alone() {
        let words = VagueWords::parse(VAGUE_WORDS_BUILTIN).unwrap();
        assert!(words
            .find("fast: opens a file in under 2 seconds")
            .is_empty());
        assert!(words.find("Good, at least 90% of pages").is_empty());
        assert!(words
            .find("easy, but if the file is empty show a message")
            .is_empty());
        assert!(words.find("Save a recipe, search recipes").is_empty());
        assert!(
            words.find("I'd like to merge two PDFs").is_empty(),
            "I'd like is a request, not a comparison"
        );
        assert!(words.find("").is_empty());
    }

    #[test]
    fn the_word_list_is_data_a_workspace_can_edit() {
        let dir = crate::plan_gen::ScratchDir::create().unwrap();
        assert!(VagueWords::load(dir.path()).find("snappy").is_empty());
        std::fs::create_dir_all(dir.path().join(".prism/plan")).unwrap();
        std::fs::write(
            dir.path().join(VAGUE_WORDS_REL),
            "[vague]\nwords = [\"snappy\"]\n",
        )
        .unwrap();
        let words = VagueWords::load(dir.path());
        assert_eq!(words.find("snappy please"), ["snappy"]);
        assert!(
            words.find("fast").is_empty(),
            "the edited list replaces the built-in one"
        );
        // A broken file falls back to the built-in list.
        std::fs::write(dir.path().join(VAGUE_WORDS_REL), "not = [toml").unwrap();
        assert_eq!(VagueWords::load(dir.path()).find("fast"), ["fast"]);
    }

    #[test]
    fn vague_answers_are_limited_to_the_room_left_in_the_session() {
        let words = VagueWords::parse(VAGUE_WORDS_BUILTIN).unwrap();
        let answers: Vec<VagueAnswer> = ["fast", "easy", "modern", "good"]
            .iter()
            .enumerate()
            .map(|(i, t)| VagueAnswer {
                field: format!("f{i}"),
                text: t.to_string(),
            })
            .collect();
        assert_eq!(
            words
                .vague_answers(&answers, MAX_REWRITES_PER_SESSION)
                .len(),
            3
        );
        assert_eq!(words.vague_answers(&answers, 1).len(), 1);
        assert!(words.vague_answers(&answers, 0).is_empty());
    }

    #[test]
    fn rewrites_are_validated_against_what_was_asked() {
        let asked = vec![(
            VagueAnswer {
                field: "constraints".into(),
                text: "Make it fast".into(),
            },
            vec!["fast".to_string()],
        )];
        let reply = json!([
            {"field": "constraints", "rewrites": ["Make it fast", "Opens a 50-page file in under 2 seconds", "Opens in under 2 seconds", "third"], "why": "w"},
            {"field": "unknown", "rewrites": ["x"]}
        ]);
        let out = parse_rewrites(&reply, &asked);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].rewrites.len(),
            2,
            "at most two, and never the original"
        );
        assert_eq!(out[0].original, "Make it fast");
        assert_eq!(out[0].vague_terms, ["fast"]);
        assert!(
            parse_rewrites(&json!([{"field": "constraints", "rewrites": []}]), &asked).is_empty()
        );
    }

    #[test]
    fn the_record_round_trips_through_the_workspace() {
        let dir = crate::plan_gen::ScratchDir::create().unwrap();
        assert!(SpecRecord::load(dir.path()).is_empty());
        let record = SpecRecord {
            checks: vec![SpecCheck {
                text: "c".into(),
                source: CheckSource::UserConfirmed,
                user_will_verify: true,
            }],
            decisions: vec![EdgeDecision {
                question: "q".into(),
                choice: "a".into(),
                user_decided: true,
                ..Default::default()
            }],
            clarifications: vec![Clarification {
                field: "constraints".into(),
                original: "fast".into(),
                chosen: "under 2 seconds".into(),
            }],
        };
        record.save(dir.path()).unwrap();
        assert_eq!(SpecRecord::load(dir.path()), record);
        assert_eq!(record.checks_for_person().len(), 1);
    }
}
