//! The planning helpers for people who are not specialists: "how we'll know it works" checks,
//! "what should happen when...?" questions and sharper versions of vague answers. A fake planner
//! harness answers by step; nothing here needs a model.

use prism_core::cli::run_plan_generate_with_adapter;
use prism_core::decisions::{
    CheckSource, EdgeDecision, PlanDecisions, SpecCheck, SpecRecord, VagueAnswer,
};
use prism_core::plan_gen::{
    apply_plan_decisions_with, generate_plan, starter_config, suggest_rewrites_with,
    write_project_workspace, PlanOptions, PlanProgress, PlanRequest, ProjectFiles, ScratchDir,
};
use prism_core::{
    read_board, AgentSignal, GeneratedPlan, HarnessAdapter, HarnessCommandSpec, HarnessError,
    HarnessInvocation, HarnessOutput, PrismConfig, TicketDag, TokenUsage,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

type Script = dyn Fn(&str, &str) -> Result<String, HarnessError> + Send + Sync;

struct FakePlanner {
    script: Box<Script>,
    calls: Mutex<Vec<(String, String)>>,
}

impl FakePlanner {
    fn new(
        script: impl Fn(&str, &str) -> Result<String, HarnessError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            script: Box::new(script),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn steps(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.0.clone())
            .collect()
    }

    fn prompt_of(&self, step: &str) -> String {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.0 == step)
            .map(|c| c.1.clone())
            .unwrap_or_default()
    }
}

impl HarnessAdapter for FakePlanner {
    fn name(&self) -> &str {
        "fake-planner"
    }

    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from("fake-planner"),
            args: vec![],
            working_dir: invocation.working_dir.clone(),
            env: invocation.env.clone(),
        }
    }

    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let step = invocation
            .env
            .iter()
            .find(|(k, _)| k == "PRISM_PLAN_STEP")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        self.calls
            .lock()
            .unwrap()
            .push((step.clone(), invocation.prompt.clone()));
        let text = (self.script)(&step, &invocation.prompt)?;
        let signal = AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "planned".into(),
            notes: None,
        };
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: format!(
                "Here it is.\n```json\n{text}\n```\n{}",
                serde_json::to_string(&signal).unwrap()
            ),
            stderr: String::new(),
            signal,
            usage: Some(TokenUsage {
                input_tokens: 100,
                output_tokens: 20,
                cost_micro_usd: 150,
                dispatches: 1,
                turns: 1,
                ..TokenUsage::default()
            }),
            session_id: None,
            permission_denials: vec![],
        })
    }

    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(vec![])
    }
}

/// Keep tests away from the user's real price cache and the network: every test process uses
/// its own empty pricing cache and offline pricing.
fn isolate_pricing() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempdir::registered(format!("prism-test-cache-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PRISM_CACHE_DIR", &dir);
        std::env::set_var("PRISM_PRICING_OFFLINE", "1");
    });
}

fn temp_dir(tag: &str) -> PathBuf {
    isolate_pricing();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-dec-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn config() -> PrismConfig {
    starter_config("custom", "big-model", "small-model")
}

fn request() -> PlanRequest {
    PlanRequest {
        project_name: "Paper Tool".into(),
        target_user: "Someone who works with PDFs".into(),
        core_workflows: "Open, merge and fill in PDFs".into(),
        constraints: "Runs offline".into(),
        ..PlanRequest::default()
    }
}

fn no_progress(_: PlanProgress) {}

fn outline(extra: Value) -> String {
    let mut base = json!({
        "spec_markdown": "# Spec\n\nPDF tool.\n\n## Stack\nChosen stack.\n",
        "stack": "the chosen stack",
        "stack_justification": "Simplest that fits.",
        "project_id": "paper-tool",
        "project_summary": "A PDF tool for people who work with PDFs.",
        "domain_profile": "ui_ux_app",
        "architectural_layers": ["Core", "UI"],
        "output_layers": ["UI"],
        "gate_commands": ["run-checks"],
        "conventions": {"source_roots": ["."], "test_location": "t/", "shared_files": []},
        "milestones": [{"id": "m1", "version": "v0.1.0", "label": "Demo"}],
        "epics": [{"id": "E1", "title": "Area", "scope": "All of it.", "milestone_id": "m1", "depends_on": []}],
    });
    for (k, v) in extra.as_object().unwrap() {
        base[k] = v.clone();
    }
    base.to_string()
}

fn slices() -> String {
    json!({"slices": [
        {"key": "open", "title": "Open a PDF", "description": "Open one.",
         "acceptance_criteria": ["a file opens"], "owned_paths": ["src/open.rs"],
         "layers_impacted": ["Core", "UI"], "depends_on": []},
        {"key": "merge", "title": "Merge PDFs", "description": "Merge two.",
         "acceptance_criteria": ["two files merge"], "owned_paths": ["src/merge.rs"],
         "layers_impacted": ["Core", "UI"], "depends_on": ["open"]}
    ]})
    .to_string()
}

fn proposals_extra() -> Value {
    json!({
        "verification_checks": [
            {"text": "Open a 50-page PDF and the first page shows in under 2 seconds", "why": "Opening is the first thing anyone does."},
            {"text": "Merge two PDFs and the result has every page in the order you chose", "why": "Merging must not lose pages."},
            {"text": "Fill in a form field, save, reopen, and your text is still there", "why": "Saved work must survive."}
        ],
        "edge_case_questions": [
            {"question": "What should happen when a PDF is password-protected?", "why": "People hit this on day one.",
             "options": ["Ask for the password", "Refuse to open it", "Open it read-only"]},
            {"question": "What should happen when two PDFs have different page sizes?", "why": "Merging mixes sizes.",
             "options": ["Keep each page's size", "Scale all pages to the first one's size"]}
        ]
    })
}

fn planner_with(extra: Value) -> FakePlanner {
    FakePlanner::new(move |step, _prompt| {
        Ok(match step {
            "outline" => outline(extra.clone()),
            s if s.starts_with("epic:") => slices(),
            "decisions" => json!({"ticket_criteria": [
                {"ticket": "T01", "criteria": ["a file opens", "When a PDF is password-protected, the app asks for the password", "A 50-page file shows page one in under 2 seconds", "a fourth that is cut"], "covers": ["C1", "D1"]},
                {"ticket": "T02", "criteria": ["Merging two PDFs keeps every page in the chosen order"]},
                {"ticket": "T99", "criteria": ["unknown slice"]}
            ]})
            .to_string(),
            _ => json!({"note": "no estimate"}).to_string(),
        })
    })
}

fn plan_with(planner: &FakePlanner) -> GeneratedPlan {
    let scratch = temp_dir("gen");
    let plan =
        generate_plan(&config(), planner, &request(), &scratch, 2, &no_progress).expect("plan");
    let _ = std::fs::remove_dir_all(&scratch);
    plan
}

fn apply(planner: &FakePlanner, plan: GeneratedPlan, decisions: &PlanDecisions) -> GeneratedPlan {
    let root = temp_dir("apply-root");
    let scratch = temp_dir("apply");
    let out = apply_plan_decisions_with(
        &config(),
        planner,
        plan,
        decisions,
        &scratch,
        &no_progress,
        &PlanOptions {
            prompt_root: &root,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
    );
    let _ = std::fs::remove_dir_all(&scratch);
    let _ = std::fs::remove_dir_all(&root);
    out
}

#[test]
fn the_plan_carries_the_planners_checks_and_questions_within_the_limits() {
    let planner = planner_with(proposals_extra());
    let plan = plan_with(&planner);
    assert_eq!(plan.proposals.checks.len(), 3);
    assert!(plan.proposals.checks[0].text.contains("under 2 seconds"));
    assert!(!plan.proposals.checks[0].why.is_empty());
    assert_eq!(plan.proposals.questions.len(), 2);
    assert_eq!(plan.proposals.questions[0].options.len(), 3);
    assert_eq!(plan.proposals.questions[1].options.len(), 2);
    // Asking costs no extra call, and nothing is stored before a person answers.
    assert_eq!(
        planner.steps().iter().filter(|s| *s == "outline").count(),
        1
    );
    assert!(plan.spec_record.checks.is_empty() && plan.spec_record.decisions.is_empty());
    assert!(!plan.prd_markdown.contains("Decisions and edge cases"));
    // The outline prompt asks for both, in the editable markdown.
    let prompt = planner.prompt_of("outline");
    assert!(prompt.contains("verification_checks") && prompt.contains("edge_case_questions"));
}

#[test]
fn too_many_checks_questions_or_chips_are_cut_to_the_limits() {
    let checks: Vec<Value> = (0..9)
        .map(|i| json!({"text": format!("check {i}")}))
        .collect();
    let questions: Vec<Value> = (0..6)
        .map(|i| json!({"question": format!("What should happen when {i}?"), "options": ["a", "b", "c", "d", "e"]}))
        .collect();
    let planner =
        planner_with(json!({"verification_checks": checks, "edge_case_questions": questions}));
    let plan = plan_with(&planner);
    assert_eq!(plan.proposals.checks.len(), 5);
    assert_eq!(plan.proposals.questions.len(), 3);
    assert!(plan
        .proposals
        .questions
        .iter()
        .all(|q| q.options.len() == 3));
}

#[test]
fn a_model_that_omits_or_garbles_them_still_gets_a_plan_without_questions() {
    for extra in [
        json!({}),
        json!({"verification_checks": "none", "edge_case_questions": {"a": 1}}),
        json!({"edge_case_questions": [{"question": "What should happen when x?", "options": ["only one"]}]}),
    ] {
        let planner = planner_with(extra);
        let plan = plan_with(&planner);
        assert!(plan.proposals.is_empty(), "{:?}", plan.proposals);
        assert_eq!(plan.dag.tickets.len(), 2);
        // Nothing to apply: no further planner call.
        let before = planner.steps().len();
        let again = apply(&planner, plan, &PlanDecisions::default());
        assert_eq!(planner.steps().len(), before);
        assert!(again.spec_record.is_empty());
    }
}

fn decisions() -> PlanDecisions {
    PlanDecisions {
        checks: vec![
            SpecCheck {
                text: "Open a 50-page PDF and the first page shows in under 2 seconds".into(),
                source: CheckSource::AgentProposed,
                user_will_verify: false,
            },
            SpecCheck {
                text: "Dragging a page thumbnail reorders it".into(),
                source: CheckSource::UserConfirmed,
                user_will_verify: true,
            },
        ],
        decisions: vec![EdgeDecision {
            question: "What should happen when a PDF is password-protected?".into(),
            choice: "Ask for the password".into(),
            user_decided: true,
            ..Default::default()
        }],
    }
}

#[test]
fn confirmed_checks_and_decisions_are_stored_tagged_and_become_acceptance_criteria() {
    let planner = planner_with(proposals_extra());
    let plan = plan_with(&planner);
    let plan = apply(&planner, plan, &decisions());

    // Stored with their tags.
    assert_eq!(plan.spec_record.checks.len(), 2);
    assert_eq!(
        plan.spec_record.checks[1].source,
        CheckSource::UserConfirmed
    );
    assert!(plan.spec_record.checks[1].user_will_verify);
    assert_eq!(
        plan.spec_record.checks[0].source,
        CheckSource::AgentProposed
    );
    assert!(plan.spec_record.decisions[0].user_decided);

    // The specification gets both sections.
    let spec = &plan.prd_markdown;
    assert!(spec.contains("## How we'll know it works"), "{spec}");
    assert!(spec.contains(
        "(source: user-confirmed; the person will check this one in the final walkthrough)"
    ));
    assert!(spec.contains("(source: agent-proposed)"));
    assert!(spec.contains("## Decisions and edge cases"));
    assert!(spec.contains("- Question: What should happen when a PDF is password-protected?"));
    assert!(spec.contains("  - Choice: Ask for the password"));
    assert!(spec.contains("  - user_decided: true"));

    // The slicer prompt names every check and decision.
    let prompt = planner.prompt_of("decisions");
    assert!(
        prompt.contains("C2: Dragging a page thumbnail reorders it"),
        "{prompt}"
    );
    assert!(prompt.contains(
        "D1: What should happen when a PDF is password-protected? Decision: Ask for the password"
    ));
    assert!(prompt.contains("T01 [") && prompt.contains("a file opens"));

    // Criteria reach the slices: capped at three, unknown slices ignored.
    let t1 = plan.dag.tickets.iter().find(|t| t.id == "T01").unwrap();
    assert_eq!(t1.acceptance_criteria.len(), 3);
    assert!(t1.acceptance_criteria[1].contains("password-protected"));
    let t2 = plan.dag.tickets.iter().find(|t| t.id == "T02").unwrap();
    assert_eq!(
        t2.acceptance_criteria,
        ["Merging two PDFs keeps every page in the chosen order"]
    );
    assert!(plan
        .warnings
        .iter()
        .all(|w| w.code != "decisions_not_sliced"));
    assert!(plan.planning_calls.iter().any(|c| c.label == "decisions"));

    // Applying again replaces the sections instead of repeating them.
    let again = apply(&planner, plan, &decisions());
    assert_eq!(
        again
            .prd_markdown
            .matches("## Decisions and edge cases")
            .count(),
        1
    );
    assert_eq!(
        again
            .prd_markdown
            .matches("## How we'll know it works")
            .count(),
        1
    );
}

#[test]
fn when_the_model_cannot_slice_the_decisions_they_are_kept_and_a_warning_says_so() {
    let planner = FakePlanner::new(|step, _| {
        if step == "decisions" {
            return Err(HarnessError::MissingSignal {
                stdout: "planner is down".into(),
            });
        }
        Ok(match step {
            "outline" => outline(proposals_extra()),
            s if s.starts_with("epic:") => slices(),
            _ => json!({"note": "x"}).to_string(),
        })
    });
    let plan = plan_with(&planner);
    let before: Vec<_> = plan
        .dag
        .tickets
        .iter()
        .map(|t| t.acceptance_criteria.clone())
        .collect();
    let plan = apply(&planner, plan, &decisions());
    assert!(plan
        .warnings
        .iter()
        .any(|w| w.code == "decisions_not_sliced"));
    assert_eq!(
        plan.dag
            .tickets
            .iter()
            .map(|t| t.acceptance_criteria.clone())
            .collect::<Vec<_>>(),
        before
    );
    assert_eq!(
        plan.spec_record.checks.len(),
        2,
        "still kept for the walkthrough"
    );
    assert!(plan.prd_markdown.contains("## Decisions and edge cases"));
}

#[test]
fn creating_the_project_writes_the_record_and_logs_the_approval_with_its_time() {
    let planner = planner_with(proposals_extra());
    let plan = apply(&planner, plan_with(&planner), &decisions());
    let base = temp_dir("write");
    let ws = base.join("paper-tool");
    std::fs::create_dir_all(&ws).unwrap();
    write_project_workspace(
        &ws,
        &config(),
        &ProjectFiles {
            spec_markdown: &plan.prd_markdown,
            dag: &plan.dag,
            launch_config: None,
            planning_calls: &[],
            agent_template_root: None,
            spec_record: Some(&plan.spec_record),
            approved_by: Some("wizard"),
            defer_initial_commit: false,
        },
    )
    .unwrap();
    let record = SpecRecord::load(&ws);
    assert_eq!(record, plan.spec_record);
    let json: Value =
        serde_json::from_str(&std::fs::read_to_string(ws.join(".prism/spec-record.json")).unwrap())
            .unwrap();
    assert_eq!(json["checks"][1]["source"], "user-confirmed");
    assert_eq!(json["checks"][1]["user_will_verify"], true);
    assert_eq!(json["decisions"][0]["user_decided"], true);
    assert!(
        ws.join(".prism/plan/vague-words.toml").is_file(),
        "the editable word list is written"
    );

    let approval = read_board(&ws)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("plan_approved"))
        .expect("an approval event");
    assert_eq!(approval.author_role, "human");
    assert_eq!(approval.meta_str("approved_by"), Some("wizard"));
    assert!(approval.meta_str("approved_at").is_some());
    assert!(approval.timestamp_epoch_secs > 0);
    assert!(approval.body.contains("2 slice(s)"), "{}", approval.body);
    assert!(
        approval.body.contains("2 of them confirmed by a person"),
        "{}",
        approval.body
    );
    let dag = TicketDag::load_from_file(ws.join(".prism/tickets-dag.json")).unwrap();
    dag.validate().unwrap();

    // No approver, no event.
    let other = base.join("other");
    std::fs::create_dir_all(&other).unwrap();
    write_project_workspace(
        &other,
        &config(),
        &ProjectFiles {
            spec_markdown: &plan.prd_markdown,
            dag: &plan.dag,
            launch_config: None,
            planning_calls: &[],
            agent_template_root: None,
            spec_record: None,
            approved_by: None,
            defer_initial_commit: false,
        },
    )
    .unwrap();
    assert!(read_board(&other)
        .unwrap()
        .iter()
        .all(|e| e.meta_str("outcome") != Some("plan_approved")));
    assert!(!other.join(".prism/spec-record.json").exists());
    let _ = std::fs::remove_dir_all(&base);
}

// ---------------------------------------------------------------------------------------------
// CLI parity
// ---------------------------------------------------------------------------------------------

const ARGS: [&str; 8] = [
    "--name",
    "Paper Tool",
    "--user",
    "Someone who works with PDFs",
    "--workflows",
    "Open, merge and fill in PDFs",
    "--constraints",
    "Runs offline",
];

fn cli(extra: &[&str], planner: &FakePlanner) -> String {
    let ws = temp_dir("cli");
    let mut args: Vec<&str> = ARGS.to_vec();
    args.extend_from_slice(&["--dry-run", "--harness", "custom"]);
    args.extend_from_slice(extra);
    let out = run_plan_generate_with_adapter(&args, &ws, planner).expect("plan");
    let _ = std::fs::remove_dir_all(&ws);
    out
}

#[test]
fn the_non_interactive_cli_goes_on_with_agent_proposed_checks_and_the_planners_picks() {
    let planner = planner_with(proposals_extra());
    let out = cli(&[], &planner);
    assert!(out.contains("How we'll know it works:"), "{out}");
    assert!(
        out.contains("Open a 50-page PDF") && out.contains("[agent-proposed]"),
        "{out}"
    );
    assert!(out.contains("Decisions and edge cases:"), "{out}");
    assert!(
        out.contains("What should happen when a PDF is password-protected? -> Ask for the password [the planner's pick: nobody was asked]"),
        "{out}"
    );
    assert!(out.contains("Questions you can still answer"), "{out}");
    assert!(out.contains("1. What should happen when a PDF is password-protected? Options: Ask for the password / Refuse to open it / Open it read-only"), "{out}");
    assert!(planner.steps().contains(&"decisions".to_string()));
}

#[test]
fn the_cli_takes_answers_from_flags_and_from_a_file() {
    let planner = planner_with(proposals_extra());
    let out = cli(
        &[
            "--decide",
            "1=Refuse to open it",
            "--decide",
            "What should happen when two PDFs have different page sizes?=Keep each page's size",
            "--check",
            "Merge two PDFs and keep every page",
            "--check-self",
            "The thumbnails look right to me",
        ],
        &planner,
    );
    assert!(
        out.contains("-> Refuse to open it [decided by you]"),
        "{out}"
    );
    assert!(
        out.contains("-> Keep each page's size [decided by you]"),
        "{out}"
    );
    assert!(
        out.contains("Merge two PDFs and keep every page [user-confirmed]"),
        "{out}"
    );
    assert!(
        out.contains("[user-confirmed, you will check this one in the final walkthrough]"),
        "{out}"
    );
    assert!(
        !out.contains("[agent-proposed]"),
        "own checks replace the proposed ones: {out}"
    );
    assert!(!out.contains("Questions you can still answer"), "{out}");

    // The same through an answers file.
    let dir = temp_dir("answers");
    let file = dir.join("answers.json");
    std::fs::write(
        &file,
        json!({"checks": [{"text": "Fill in a field and it survives a reopen", "user_will_verify": true}],
               "decisions": [{"question": "1", "choice": "Open it read-only"}]})
        .to_string(),
    )
    .unwrap();
    let planner = planner_with(proposals_extra());
    let out = cli(&["--answers", file.to_str().unwrap()], &planner);
    assert!(
        out.contains("-> Open it read-only [decided by you]"),
        "{out}"
    );
    assert!(
        out.contains("Fill in a field and it survives a reopen [user-confirmed, you will check"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);

    assert!(run_plan_generate_with_adapter(
        &[&ARGS[..], &["--decide", "no equals sign"]].concat(),
        &dir,
        &planner_with(json!({}))
    )
    .is_err());
}

#[test]
fn skip_suggestions_and_a_silent_planner_leave_the_cli_path_as_it_was() {
    let planner = planner_with(proposals_extra());
    let out = cli(&["--skip-suggestions"], &planner);
    assert!(!out.contains("How we'll know it works"), "{out}");
    assert!(!planner.steps().contains(&"decisions".to_string()));

    let planner = planner_with(json!({}));
    let out = cli(&[], &planner);
    assert!(!out.contains("Decisions and edge cases"), "{out}");
    assert!(!planner.steps().contains(&"decisions".to_string()));
}

// ---------------------------------------------------------------------------------------------
// Vague answers
// ---------------------------------------------------------------------------------------------

fn rewriter(reply: Value) -> FakePlanner {
    FakePlanner::new(move |_step, _prompt| Ok(reply.to_string()))
}

fn suggest(
    planner: &FakePlanner,
    answers: &[(&str, &str)],
    used: usize,
) -> Vec<prism_core::decisions::RewriteSuggestion> {
    let root = temp_dir("rw-root");
    let scratch = ScratchDir::create().unwrap();
    let answers: Vec<VagueAnswer> = answers
        .iter()
        .map(|(f, t)| VagueAnswer {
            field: f.to_string(),
            text: t.to_string(),
        })
        .collect();
    let out = suggest_rewrites_with(
        &config(),
        planner,
        "Paper Tool",
        &answers,
        used,
        scratch.path(),
        &PlanOptions {
            prompt_root: &root,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    out
}

#[test]
fn vague_answers_get_at_most_two_concrete_rewrites_and_clear_ones_cost_nothing() {
    let planner = rewriter(json!({"rewrites": [
        {"field": "constraints", "why": "\"fast\" has no number.",
         "rewrites": ["Opening a 50-page PDF shows page one in under 2 seconds", "Every button responds in under 100 ms", "a third"]}
    ]}));
    let out = suggest(
        &planner,
        &[
            ("core_workflows", "Merge two PDFs and fill in a form"),
            ("constraints", "It should be fast"),
        ],
        0,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].field, "constraints");
    assert_eq!(out[0].original, "It should be fast");
    assert_eq!(out[0].rewrites.len(), 2);
    assert_eq!(out[0].vague_terms, ["fast"]);
    // Only the vague answer was sent.
    let prompt = planner.prompt_of("rewrite");
    assert!(
        prompt.contains("`constraints`") && !prompt.contains("`core_workflows`"),
        "{prompt}"
    );

    // Nothing vague: no model call at all.
    let quiet = rewriter(json!({"rewrites": []}));
    assert!(suggest(&quiet, &[("core_workflows", "Merge two PDFs")], 0).is_empty());
    assert!(quiet.steps().is_empty());
}

#[test]
fn a_session_gets_about_three_rewrites_in_all() {
    let planner = rewriter(json!({"rewrites": [
        {"field": "a", "rewrites": ["x1"]}, {"field": "b", "rewrites": ["x2"]}, {"field": "c", "rewrites": ["x3"]}, {"field": "d", "rewrites": ["x4"]}
    ]}));
    let answers = [("a", "fast"), ("b", "easy"), ("c", "modern"), ("d", "good")];
    assert_eq!(suggest(&planner, &answers, 0).len(), 3);
    assert_eq!(suggest(&planner, &answers, 2).len(), 1);
    let calls_before = planner.steps().len();
    assert!(suggest(&planner, &answers, 3).is_empty());
    assert_eq!(planner.steps().len(), calls_before, "no room left, no call");
}

#[test]
fn an_unusable_rewrite_reply_means_no_card() {
    let planner = rewriter(
        json!({"rewrites": [{"field": "constraints", "rewrites": ["It should be fast"]}]}),
    );
    assert!(suggest(&planner, &[("constraints", "It should be fast")], 0).is_empty());
}

#[path = "support/tempdir.rs"]
mod tempdir;
