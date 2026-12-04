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

// ---------------------------------------------------------------------------------------------
// The UI guide in the prompts: present with PRISM's guide, absent without one, custom when set
// ---------------------------------------------------------------------------------------------

use prism_core::design::DesignContext;
use prism_core::prompts::{self, Data};

fn workspace(tag: &str) -> std::path::PathBuf {
    let root = tempdir::registered(format!(
        "prism-ui-prompts-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    prompts::ensure_files(&root);
    root
}

fn design(guide: &str, prism: bool, phone: bool) -> DesignContext {
    DesignContext {
        guide: guide.to_string(),
        prism,
        phone,
        warning: None,
    }
}

/// The prompts that build, review or plan UI, with the data they need to render sensibly.
fn ui_prompts(root: &std::path::Path, design: &DesignContext) -> Vec<(&'static str, String)> {
    let data = |d: Data| design.apply(d);
    let frame = data(
        Data::new()
            .set("project.summary", "A PDF viewer")
            .set("domain_profile", "ui_ux_app")
            .flag("visual_check", true)
            .flag("can_regress", true)
            .set("scratch", "/tmp/s"),
    );
    let verify = data(
        Data::new()
            .set("project.summary", "A PDF viewer")
            .set("domain_profile", "ui_ux_app")
            .set("scratch", "/tmp/s"),
    );
    let walk = data(
        Data::new()
            .set("project.summary", "A PDF viewer")
            .set("domain_profile", "ui_ux_app")
            .flag("is_gui", true)
            .set("scratch", "/tmp/s"),
    );
    let outline = data(
        Data::new()
            .set("project_name", "Folio")
            .flag("has_scaffolds", true),
    );
    let area = data(
        Data::new()
            .set("project_name", "Folio")
            .set("area.id", "a1"),
    );
    let inc_outline = data(Data::new().set("project_name", "Folio"));
    let inc_area = data(
        Data::new()
            .set("project_name", "Folio")
            .set("area.id", "n1"),
    );
    let planner = data(
        Data::new()
            .flag("is_acceptance", true)
            .set("subject.id", "acceptance:round-1"),
    );
    let spec = data(Data::new());
    let review = data(
        Data::new()
            .set("project.summary", "A PDF viewer")
            .set("domain_profile", "ui_ux_app")
            .flag("can_regress", true)
            .flag("is_review", true)
            .set("scratch", "/tmp/s"),
    );
    let mut all: Vec<(&'static str, String)> = [
        ("slice/frame", frame),
        ("milestone/verify", verify),
        ("acceptance/walkthrough", walk),
        ("plan/outline", outline),
        ("plan/area", area),
        ("plan/increment-outline", inc_outline),
        ("plan/increment-area", inc_area),
        ("planner/intervention", planner),
        ("plan/spec-design", spec),
    ]
    .into_iter()
    .map(|(name, d)| (name, prompts::render(root, name, &d)))
    .collect();
    // The review step of a slice: the guide's "Review" rules instead of its "Quick card".
    all.push((
        "slice/frame#review",
        prompts::render(root, "slice/frame", &review),
    ));
    all
}

fn find<'a>(all: &'a [(&'static str, String)], name: &str) -> &'a str {
    &all.iter().find(|(n, _)| *n == name).unwrap().1
}

#[test]
fn ui_prompts_cite_the_guide_and_its_rule_ids_when_the_project_has_prisms_guide() {
    let root = workspace("prism");
    let all = ui_prompts(&root, &design("docs/ui-guide.md", true, true));
    for (name, text) in &all {
        assert!(
            text.contains("docs/ui-guide.md"),
            "{name} lacks the guide path"
        );
        assert!(
            !text.contains("{{design"),
            "{name} leaves a design placeholder"
        );
    }
    let frame = find(&all, "slice/frame");
    assert!(
        frame.contains("Quick card") && !frame.contains("UI-33"),
        "{frame}"
    );
    let review = find(&all, "slice/frame#review");
    assert!(
        review.contains("UI-33") && !review.contains("Quick card"),
        "{review}"
    );
    assert!(frame.contains("390 x 844"));
    assert!(frame.contains("do one quick visual self-check at 1280 x 800 and at 390 x 844"));
    for name in ["milestone/verify", "acceptance/walkthrough"] {
        let t = find(&all, name);
        assert!(
            t.contains("\"Review\" section") && t.contains("UI-33"),
            "{name}"
        );
        assert!(
            t.contains("Phone pass") && t.contains("390 x 844"),
            "{name}"
        );
    }
    let walk = find(&all, "acceptance/walkthrough");
    assert!(walk.contains("03-export-phone.png"));
    assert!(walk.contains("Severity of a broken UI rule"));
    let area = find(&all, "plan/area");
    assert!(area.contains("UI-48") && area.contains("phone width (390 x 844, touch)"));
    let inc_area = find(&all, "plan/increment-area");
    assert!(inc_area.contains("UI-48") && inc_area.contains("phone width (390 x 844, touch)"));
    let inc_outline = find(&all, "plan/increment-outline");
    assert!(inc_outline.contains("glossary") && inc_outline.contains("also works at phone width"));
    let outline = find(&all, "plan/outline");
    assert!(outline.contains("\"Design\" section") && outline.contains("glossary"));
    assert!(outline.contains("every capability also works at phone width"));
    assert!(outline.contains("`shell` parameter is exactly `simple`, `workspace` or `data`"));
    assert!(find(&all, "planner/intervention").contains("UI-33"));
    assert!(find(&all, "plan/spec-design").contains("`UI-01` to `UI-99`"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ui_prompts_carry_nothing_of_the_guide_when_the_design_system_is_none() {
    let root = workspace("none");
    let baseline_root = workspace("none-b");
    let all = ui_prompts(&root, &DesignContext::none());
    for (name, text) in &all {
        if *name == "plan/spec-design" {
            // Never rendered without a guide (PRISM appends it only when there is one).
            continue;
        }
        for needle in [
            "UI guide",
            "Phone pass",
            "390",
            "UI-",
            "Quick card",
            "phone width",
        ] {
            assert!(
                !text.contains(needle),
                "{name} still says {needle:?}:\n{text}"
            );
        }
        assert!(!text.contains("{{design"), "{name}");
    }
    // The visual self-check line stays, without the sizes.
    assert!(find(&all, "slice/frame").contains("do one quick visual self-check; the full check"));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&baseline_root);
}

#[test]
fn a_custom_guide_is_cited_by_path_without_prism_rule_ids_and_phone_can_be_off() {
    let root = workspace("custom");
    let custom = ui_prompts(&root, &design("docs/design-system.md", false, true));
    for (name, text) in &custom {
        assert!(text.contains("docs/design-system.md"), "{name}");
        assert!(!text.contains("UI-"), "{name} cites a PRISM rule id");
    }
    assert!(find(&custom, "slice/frame#review").contains("or heading it breaks"));
    let no_phone = ui_prompts(&root, &design("docs/ui-guide.md", true, false));
    for (name, text) in &no_phone {
        assert!(text.contains("docs/ui-guide.md"), "{name}");
        assert!(!text.contains("390"), "{name} still has the phone pass");
        assert!(
            !text.contains("phone width"),
            "{name} still has the phone pass"
        );
    }
    assert!(find(&no_phone, "slice/frame#review").contains("UI-33"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn no_ui_wording_lives_in_rust() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    walk(&src, &mut files);
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for needle in ["Quick card", "phone width", "Phone pass", "390 x 844"] {
                assert!(
                    !line.contains(needle),
                    "{} says {needle:?}: agent wording belongs in .prism/prompts",
                    file.display()
                );
            }
            // A rule id like UI-33 (a letter after `UI-` is not one).
            if let Some(at) = line.find("UI-") {
                let rest = &line[at + 3..];
                assert!(
                    !rest.chars().next().is_some_and(|c| c.is_ascii_digit()),
                    "{} names a UI rule id: {line}",
                    file.display()
                );
            }
        }
    }
}

#[path = "support/tempdir.rs"]
mod tempdir;
