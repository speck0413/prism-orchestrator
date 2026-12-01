//! The small implementer model performs, it does not decide: QA and review rejections name ONE
//! required fix with its evidence, how-to and don'ts, and implementers never touch tests they do
//! not own. These tests read the factory markdown, which is what every dispatch loads.

use prism_core::prompts::TEMPLATES;

fn text(path: &str) -> &'static str {
    TEMPLATES
        .iter()
        .find(|t| t.path == path)
        .unwrap_or_else(|| panic!("{path} has no compiled default"))
        .default
}

#[test]
fn the_regress_format_demands_one_fix_per_defect_with_evidence_how_to_and_donts() {
    let regress = text(".prism/prompts/shared/regress.md");
    for needle in [
        "ONE required fix",
        "never \"A or B\"",
        "if X cannot run because Y, then Z",
        "the evidence that must exist when done",
        "drives the real app through <flow> and fails if <behaviour> is wrong",
        "commands, env vars, harness paths, setup",
        "operator notes",
        "do not stub the backend",
        "do not edit tests outside your owned paths",
        "do not weaken or skip a test",
        "discloses a gap against an acceptance criterion",
        "never approved",
    ] {
        assert!(
            regress.contains(needle),
            "shared/regress.md lacks {needle:?}"
        );
    }
}

#[test]
fn every_prompt_that_can_end_in_a_regress_carries_the_format() {
    for path in [
        ".prism/prompts/slice/frame.md",
        ".prism/prompts/slice/resume.md",
    ] {
        let t = text(path);
        let at = t
            .find("{{> shared/regress}}")
            .unwrap_or_else(|| panic!("{path}"));
        // Inside the block that only exists when a regress is possible.
        let before = &t[..at];
        assert!(
            before.rfind("{{#if can_regress}}") > before.rfind("{{/if}}"),
            "{path}: the regress format must sit inside `can_regress`"
        );
    }
}

#[test]
fn the_reviewer_roles_reject_a_disclosed_gap_and_never_offer_alternatives() {
    for path in [
        ".prism/agents/e2e-qa-reviewer.md",
        ".prism/agents/high-stakes-reviewer.md",
        ".prism/agents/qa-style-reviewer.md",
    ] {
        let t = text(path);
        assert!(t.contains("never alternatives"), "{path}");
        assert!(t.contains("gap against"), "{path}");
        assert!(
            t.contains("never `advance`") || t.contains("never an `advance`"),
            "{path}"
        );
        assert!(!t.contains(" OR "), "{path} must not model alternatives");
    }
    let qa = text(".prism/agents/e2e-qa-reviewer.md");
    assert!(qa.contains("UI tests still use the IPC stand-in"));
    assert!(qa.contains("single required fix") || qa.contains("one fix that closes it"));
}

#[test]
fn the_implementer_rule_is_one_instruction_not_a_decision_tree() {
    let rules = text(".prism/prompts/shared/rules.md");
    assert!(rules.contains("Never edit, skip or weaken a test you do not own to get green"));
    assert!(rules.contains("`blocked` with `\"kind\": \"environment\"`"));
    assert!(rules.contains("clean-base result"));
    for role in [
        ".prism/agents/implementer.md",
        ".prism/agents/e2e-implementer.md",
    ] {
        assert!(text(role).contains("`\"kind\": \"decision\"`"), "{role}");
        assert!(text(role).contains("up to 3 numbered options"), "{role}");
    }
    let gate = text(".prism/prompts/notes/merge-gate-failure.md");
    assert!(gate.contains("Never edit, skip, weaken or delete a test outside your owned paths"));
    assert!(!gate.contains("unless you prove otherwise"));
}

#[test]
fn the_planner_is_told_an_environment_subject_allows_two_actions_and_no_test_edits() {
    let t = text(".prism/prompts/planner/intervention.md");
    for needle in [
        "ONE pass",
        "`setup_commands_add`",
        "`escalate_human`",
        "Never instruct test edits, skips, fakes or other workarounds",
    ] {
        assert!(t.contains(needle), "intervention.md lacks {needle:?}");
    }
}
