//! The planner stages of "Add to this project" (`increment::plan_increment_with`).
//!
//! It lives next to plan generation because it reuses its machinery as it is: the planner
//! caller (usage waits, fallbacks, one retry of an unusable reply), the area prompt's reply
//! format and lint, slice normalisation and the merge of slices into tickets. What differs is
//! only that the planner sees the existing plan, may depend on existing tickets, and ends in a
//! merge into the existing DAG instead of a new project. All wording is in
//! `.prism/prompts/plan/increment-*.md` and `plan/lint-messages.md`.

use super::*;
use crate::increment::{lint_increment, IncrementRequest};
use crate::increment::{merge_increment_scoped, IncrementError, IncrementPatch, IncrementPlan};

/// Longest dossier text shown to the outline call.
const DOSSIER_CHARS: usize = 6_000;
/// Rows of the existing plan shown to the planner.
const SUMMARY_TICKETS: usize = 200;
/// Label of the temporary release milestone the slices are merged under.
const NEW_MILESTONE: &str = "increment";

/// The planner's outline of an increment.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct IncrementOutline {
    #[serde(default)]
    milestone_label: String,
    #[serde(default)]
    verification_checks: serde_json::Value,
    #[serde(default)]
    edge_case_questions: serde_json::Value,
    #[serde(default)]
    epics: Vec<OutlineEpic>,
}

fn parse_increment_outline(text: &str) -> Result<IncrementOutline, String> {
    let value = extract_json_with_key(text, "epics")
        .ok_or_else(|| "the reply holds no JSON object with an `epics` list".to_string())?;
    let mut outline: IncrementOutline =
        serde_json::from_value(value).map_err(|e| format!("the outline JSON is invalid: {e}"))?;
    if outline.epics.is_empty() {
        return Err("`epics` is empty".into());
    }
    let mut seen = HashSet::new();
    for epic in &mut outline.epics {
        epic.id = epic.id.trim().to_string();
        epic.depends_on = clean(&epic.depends_on);
        epic.milestone_id = NEW_MILESTONE.to_string();
        if epic.id.is_empty() || !seen.insert(epic.id.clone()) {
            return Err(format!(
                "epic IDs must be unique and non-empty (`{}`)",
                epic.id
            ));
        }
    }
    outline.milestone_label = outline.milestone_label.trim().to_string();
    Ok(outline)
}

/// Problems of the outline a repair round can fix (dependencies between the new areas).
fn lint_increment_outline(outline: &IncrementOutline) -> Vec<LintFinding> {
    let ids: HashSet<&str> = outline.epics.iter().map(|e| e.id.as_str()).collect();
    let mut out = Vec::new();
    for epic in &outline.epics {
        for dep in &epic.depends_on {
            if !ids.contains(dep.as_str()) || dep == &epic.id {
                out.push(LintFinding::new(
                    "unknown_dependency",
                    epic.id.clone(),
                    lint_text(
                        "unknown_dependency",
                        &[("epic_id", epic.id.clone()), ("dep", dep.clone())],
                    ),
                ));
            }
        }
    }
    if out.is_empty() && epic_cycle(&outline.epics).is_some() {
        out.push(LintFinding::new(
            "dependency_cycle",
            "plan",
            lint_text("dependency_cycle", &[]),
        ));
    }
    out
}

/// Make the outline usable whatever the repair round left: unknown dependencies are dropped and a
/// cycle keeps only dependencies on earlier areas.
fn normalize_increment_outline(outline: &mut IncrementOutline) {
    let ids: HashSet<String> = outline.epics.iter().map(|e| e.id.clone()).collect();
    for epic in &mut outline.epics {
        let own = epic.id.clone();
        epic.depends_on.retain(|d| d != &own && ids.contains(d));
    }
    if epic_cycle(&outline.epics).is_some() {
        let order: HashMap<String, usize> = outline
            .epics
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), i))
            .collect();
        for (idx, epic) in outline.epics.iter_mut().enumerate() {
            epic.depends_on
                .retain(|d| order.get(d).is_some_and(|&j| j < idx));
        }
    }
}

/// What the area and spec prompts show of the existing project.
struct Context<'a> {
    dag: &'a TicketDag,
    request: &'a IncrementRequest,
    summary: String,
    spec: String,
    spec_truncated: bool,
    gate_commands: String,
    dossier: String,
    next_version: String,
    /// The scope the increment is planned in (its card goes into every prompt).
    scope: Option<crate::import::ScopeFacts>,
}

fn project_context<'a>(
    root: &Path,
    config: &PrismConfig,
    dag: &'a TicketDag,
    request: &'a IncrementRequest,
) -> Context<'a> {
    let spec_text = std::fs::read_to_string(root.join(&config.planning.spec_path))
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut gates: Vec<String> = Vec::new();
    for command in dag.tickets.iter().flat_map(|t| &t.gate_commands) {
        if !gates.contains(command) {
            gates.push(format!("`{command}`"));
        }
    }
    let dossier_dir = root.join(crate::import::IMPORT_REL_DIR);
    let scoped = request
        .scope
        .as_deref()
        .map(|id| dossier_dir.join(format!("{}.md", crate::import::dossier_stem(Some(id)))));
    let dossier = scoped
        .and_then(|path| std::fs::read_to_string(path).ok())
        .or_else(|| std::fs::read_to_string(dossier_dir.join("dossier.md")).ok())
        .unwrap_or_default();
    Context {
        dag,
        request,
        summary: match request.scope.as_deref() {
            Some(id) => crate::planner::dag_summary_for_scope(dag, id, SUMMARY_TICKETS),
            None => crate::planner::dag_summary(dag, SUMMARY_TICKETS),
        },
        spec_truncated: spec_text.chars().count() > SPEC_EXCERPT_CHARS,
        spec: spec_text.chars().take(SPEC_EXCERPT_CHARS).collect(),
        gate_commands: gates.join(", "),
        dossier: crate::board::clip(dossier.trim(), DOSSIER_CHARS),
        next_version: crate::increment::next_version(&dag.milestones),
        scope: request
            .scope
            .as_deref()
            .and_then(|id| crate::scope::load(root, id).ok())
            .map(|s| crate::import::ScopeFacts::of(&s.normalized())),
    }
}

impl Context<'_> {
    /// The values every increment prompt shares.
    fn data(&self, source: &PromptSource) -> PromptData {
        let dag = self.dag;
        let data = PromptData::new()
            .set("planner_guidance", source.guidance.clone())
            .set("project_name", dag.project_name.trim())
            .set("project.summary", dag.summary_for_prompts())
            .set("change_request", self.request.description.trim())
            .set("constraints", self.request.constraints.trim())
            .set("existing_plan", self.summary.trim_end())
            .set("layers", dag.architectural_layers.join(" | "))
            .set("output_layers", dag.output_layers.join(" | "))
            .set("gate_commands", self.gate_commands.clone())
            .set("spec_excerpt", self.spec.clone())
            .flag("spec_truncated", self.spec_truncated);
        let design = source
            .design
            .for_profile(dag.resolved_domain_profile())
            .with_planned_guide(&dag.conventions.ui_guide);
        let data = crate::import::ScopeFacts::prompt_data(data, self.scope.as_ref());
        conventions_data(design.apply(data), &dag.conventions)
    }

    fn outline_prompt(
        &self,
        source: &PromptSource,
        repair: Option<(&[LintFinding], &str)>,
    ) -> String {
        let (findings, previous) = repair.unwrap_or((&[], ""));
        let verified = self
            .dag
            .tickets
            .iter()
            .filter(|t| t.status == TicketStatus::Verified)
            .filter(|t| match (&self.request.scope, &t.scope) {
                (Some(mine), Some(theirs)) => mine == theirs,
                _ => true,
            })
            .map(|t| {
                crate::prompts::row([
                    ("id", t.id.clone()),
                    ("title", t.title.trim().to_string()),
                    ("layers", t.layers_impacted.join(", ")),
                ])
            })
            .collect();
        let data = self
            .data(source)
            .set("next_version", self.next_version.clone())
            .rows("verified", verified)
            .set("import_dossier", self.dossier.clone())
            .rows("findings", finding_rows(findings))
            .set("previous_json", previous);
        crate::prompts::render(&source.root, "plan/increment-outline", &data)
    }

    fn area_prompt(
        &self,
        source: &PromptSource,
        epics: &[OutlineEpic],
        index: usize,
        repair: Option<(&[LintFinding], &str)>,
    ) -> String {
        let (findings, previous) = repair.unwrap_or((&[], ""));
        let epic = &epics[index];
        let areas = epics
            .iter()
            .enumerate()
            .map(|(i, other)| {
                crate::prompts::row([
                    ("id", other.id.clone()),
                    ("yours", if i == index { "true" } else { "" }.to_string()),
                    ("title", other.title.trim().to_string()),
                ])
            })
            .collect();
        let data = self
            .data(source)
            .rows("areas", areas)
            .set("area.id", epic.id.clone())
            .set("area.title", epic.title.trim())
            .set("area.scope", epic.scope.trim())
            .set("area.depends_on", epic.depends_on.join(", "))
            .rows("findings", finding_rows(findings))
            .set("previous_json", previous);
        crate::prompts::render(&source.root, "plan/increment-area", &data)
    }

    fn spec_prompt(&self, source: &PromptSource, label: &str, tickets: &[Ticket]) -> String {
        let rows = tickets
            .iter()
            .map(|t| {
                crate::prompts::row([
                    ("id", t.id.clone()),
                    ("title", t.title.trim().to_string()),
                    ("criteria", t.acceptance_criteria.join(" | ")),
                ])
            })
            .collect();
        let data = self
            .data(source)
            .set("milestone_label", label)
            .rows("new_slices", rows);
        crate::prompts::render(&source.root, "plan/increment-spec", &data)
    }
}

/// Dependencies of a slice, sorted into: keys of the area's slices and `epic:` references (kept),
/// existing tickets (set aside) and everything else (reported).
struct SplitDeps {
    /// The slices with only the dependencies the area lint understands.
    inner: Vec<SliceSpec>,
    /// Existing-ticket dependencies of each slice.
    existing: Vec<Vec<String>>,
    unknown: Vec<LintFinding>,
}

fn split_deps(dag: &TicketDag, epic_id: &str, slices: &[SliceSpec]) -> SplitDeps {
    let keys: HashSet<&str> = slices.iter().map(|s| s.key.as_str()).collect();
    let mut out = SplitDeps {
        inner: slices.to_vec(),
        existing: vec![Vec::new(); slices.len()],
        unknown: Vec::new(),
    };
    for (idx, slice) in slices.iter().enumerate() {
        out.inner[idx].depends_on.clear();
        for dep in &slice.depends_on {
            let dep = dep.trim();
            if split_epic_ref(dep).is_some() || keys.contains(dep) {
                out.inner[idx].depends_on.push(dep.to_string());
            } else if dag.tickets.iter().any(|t| t.id == dep) {
                if !out.existing[idx].iter().any(|d| d == dep) {
                    out.existing[idx].push(dep.to_string());
                }
            } else {
                out.unknown.push(LintFinding::new(
                    "unknown_dependency",
                    format!("{epic_id}/{}", slice.key),
                    lint_text("unknown_dependency.4", &[("dep", dep.to_string())]),
                ));
            }
        }
    }
    out
}

/// The slices as the planner wrote them: the area's own dependencies plus the existing tickets.
fn with_existing(inner: &[SliceSpec], existing: &[Vec<String>]) -> Vec<SliceSpec> {
    inner
        .iter()
        .zip(existing)
        .map(|(slice, ext)| {
            let mut slice = slice.clone();
            slice.depends_on.extend(ext.iter().cloned());
            slice
        })
        .collect()
}

/// One decomposed area: slices that pass the area lint and the existing-ticket dependencies.
struct Area {
    inner: Vec<SliceSpec>,
    existing: Vec<Vec<String>>,
    /// What the lint still finds after the one repair round.
    remaining: Vec<LintFinding>,
}

impl Area {
    fn full(&self) -> Vec<SliceSpec> {
        with_existing(&self.inner, &self.existing)
    }
}

struct Stage<'a> {
    caller: &'a Caller<'a>,
    source: &'a PromptSource,
    context: &'a Context<'a>,
    outline: &'a Outline,
    progress: &'a (dyn Fn(PlanProgress) + Sync),
}

impl Stage<'_> {
    /// Lint, repair once (with `extra` findings from the merge, if any), normalise.
    fn finish_area(
        &self,
        idx: usize,
        mut slices: Vec<SliceSpec>,
        extra: &[LintFinding],
        label: &str,
    ) -> Result<Area, String> {
        let epic = &self.outline.epics[idx];
        let mut split = split_deps(self.context.dag, &epic.id, &slices);
        let (soft, mut findings): (Vec<LintFinding>, Vec<LintFinding>) = lint_epic(
            &self.source.root,
            self.outline,
            epic,
            &split.inner,
            &crate::domains::DomainMap::default(),
        )
        .into_iter()
        .partition(|f| f.code == "not_vertical");
        findings.extend(split.unknown.clone());
        findings.extend(extra.iter().cloned());
        let mut remaining = soft;
        if !findings.is_empty() {
            (self.progress)(PlanProgress::Repair {
                subject: format!("area {}", epic.id),
                findings: findings.len(),
            });
            let previous = serde_json::to_string_pretty(&EpicSlices {
                slices: slices.clone(),
            })
            .unwrap_or_default();
            let prompt = self.context.area_prompt(
                self.source,
                &self.outline.epics,
                idx,
                Some((&findings, &previous)),
            );
            if let Ok(repaired) = self
                .caller
                .call(&format!("{label} (repair)"), prompt)
                .and_then(|text| parse_epic_slices(&text))
            {
                if !repaired.is_empty() {
                    slices = repaired;
                }
            }
            split = split_deps(self.context.dag, &epic.id, &slices);
            remaining = lint_epic(
                &self.source.root,
                self.outline,
                epic,
                &split.inner,
                &crate::domains::DomainMap::default(),
            )
            .into_iter()
            .filter(|f| {
                matches!(
                    f.code.as_str(),
                    "unknown_layer" | "single_layer" | "not_vertical" | "unknown_dependency"
                )
            })
            .collect();
        }
        // A dependency on a ticket that does not exist is never guessed away.
        if let Some(bad) = split.unknown.first() {
            return Err(format!("{}: {}", bad.subject, bad.message));
        }
        normalize_slices(self.outline, epic, &mut split.inner);
        if split.inner.is_empty() {
            return Err("the planner returned no slices".to_string());
        }
        Ok(Area {
            inner: split.inner,
            existing: split.existing,
            remaining,
        })
    }

    fn plan_area(&self, idx: usize) -> Result<Area, String> {
        let epic = &self.outline.epics[idx];
        let label = format!("epic:{}", epic.id);
        let prompt = self
            .context
            .area_prompt(self.source, &self.outline.epics, idx, None);
        let slices = self
            .caller
            .call_parsed(&label, &prompt, parse_epic_slices)?;
        self.finish_area(idx, slices, &[], &label)
    }
}

/// The tickets of the areas, under the ids the merge will give them (the numbering continues
/// after the existing tickets), with the existing-ticket dependencies put back.
fn new_tickets(
    dag: &TicketDag,
    outline: &Outline,
    areas: &[Area],
    execution_model: &str,
) -> (Vec<Ticket>, Vec<Vec<String>>) {
    let per_epic: Vec<Vec<SliceSpec>> = areas.iter().map(|a| a.inner.clone()).collect();
    let request = PlanRequest {
        project_name: dag.project_name.clone(),
        ..PlanRequest::default()
    };
    let merged = merge_plan(&request, outline, &per_epic, execution_model);
    let mut reserved: HashSet<String> = HashSet::new();
    let mut map: HashMap<String, String> = HashMap::new();
    let mut tickets = merged.dag.tickets;
    for ticket in &tickets {
        let id = crate::planner::generate_added_id(dag, &reserved);
        reserved.insert(id.clone());
        map.insert(ticket.id.clone(), id);
    }
    let mut existing = areas.iter().flat_map(|a| a.existing.iter());
    for ticket in &mut tickets {
        let ext = existing.next().cloned().unwrap_or_default();
        let remap = |id: &String| map.get(id).cloned().unwrap_or_else(|| id.clone());
        ticket.id = map[&ticket.id].clone();
        ticket.depends_on = ticket.depends_on.iter().map(remap).collect();
        ticket.integrates = ticket.integrates.iter().map(remap).collect();
        for dep in &ext {
            if !ticket.depends_on.contains(dep) {
                ticket.depends_on.push(dep.clone());
            }
        }
        ticket.worktree_branch = None;
        ticket.milestone_id = None;
    }
    let mut ids: Vec<Vec<String>> = Vec::new();
    let mut at = 0;
    for area in areas {
        ids.push(
            tickets[at..at + area.inner.len()]
                .iter()
                .map(|t| t.id.clone())
                .collect(),
        );
        at += area.inner.len();
    }
    (tickets, ids)
}

/// Why a merge failed, as lint findings with the new ticket they name (or `plan`).
fn merge_findings(err: &IncrementError) -> Vec<LintFinding> {
    let subject = match err {
        IncrementError::UnknownLayer { ticket, .. }
        | IncrementError::UnknownDependency { ticket, .. }
        | IncrementError::SupersededDependency { ticket, .. } => ticket.clone(),
        IncrementError::NoCriteria(ticket) => ticket.clone(),
        _ => "plan".to_string(),
    };
    vec![LintFinding::new(
        "increment_merge_failed",
        subject,
        lint_text("increment_merge_failed", &[("err", err.to_string())]),
    )]
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_increment_scoped<A>(
    config: &PrismConfig,
    adapter: &A,
    root: &Path,
    dag: &TicketDag,
    req: &IncrementRequest,
    working_dir: &Path,
    progress: &(dyn Fn(PlanProgress) + Sync),
    options: &PlanOptions<'_>,
    cancel: &crate::clone::CancelFlag,
) -> Result<IncrementPlan, PlanGenError>
where
    A: HarnessAdapter + Sync,
{
    if req.description.trim().is_empty() {
        return Err(PlanGenError::EmptyBrief);
    }
    let plan_request = PlanRequest {
        planning_model: req.planning_model.clone().unwrap_or_default(),
        execution_model: req.execution_model.clone().unwrap_or_default(),
        ..PlanRequest::default()
    };
    let (planning_model, execution_model) = resolve_plan_models(config, &plan_request);
    let source = PromptSource::load(options.prompt_root, config);
    let context = project_context(root, config, dag, req);

    let (result, calls) = with_planner_caller(
        config,
        adapter,
        &planning_model,
        working_dir,
        progress,
        options,
        |caller| -> Result<IncrementPlan, PlanGenError> {
            let mut warnings: Vec<LintFinding> = Vec::new();
            if cancel.is_cancelled() {
                return Err(PlanGenError::Cancelled);
            }

            // Stage 1: one outline call that sees the existing plan.
            progress(PlanProgress::OutlineStarted {
                model: planning_model.clone(),
            });
            let prompt = context.outline_prompt(&source, None);
            let mut increment = caller
                .call_parsed("outline", &prompt, parse_increment_outline)
                .map_err(|e| {
                    if cancel.is_cancelled() {
                        PlanGenError::Cancelled
                    } else {
                        PlanGenError::Outline(e)
                    }
                })?;
            if cancel.is_cancelled() {
                return Err(PlanGenError::Cancelled);
            }
            let findings = lint_increment_outline(&increment);
            if !findings.is_empty() {
                progress(PlanProgress::Repair {
                    subject: "the outline".into(),
                    findings: findings.len(),
                });
                let previous = serde_json::to_string_pretty(&increment).unwrap_or_default();
                let prompt = context.outline_prompt(&source, Some((&findings, &previous)));
                if let Ok(repaired) = caller
                    .call("outline (repair)", prompt)
                    .and_then(|text| parse_increment_outline(&text))
                {
                    increment = repaired;
                }
                warnings.extend(lint_increment_outline(&increment));
            }
            normalize_increment_outline(&mut increment);
            let label = if increment.milestone_label.is_empty() {
                req.description.trim().chars().take(60).collect::<String>()
            } else {
                increment.milestone_label.clone()
            };

            // The shape the area lint and the slice merge work on: the existing project's own
            // layers and conventions, one new milestone, no skeleton.
            let outline = Outline {
                architectural_layers: dag.architectural_layers.clone(),
                output_layers: dag.output_layers.clone(),
                conventions: dag.conventions.clone(),
                prerequisites: dag.prerequisites.clone(),
                milestones: vec![OutlineMilestone {
                    id: NEW_MILESTONE.to_string(),
                    version: context.next_version.clone(),
                    label: label.clone(),
                }],
                epics: increment.epics.clone(),
                import: true,
                ..Outline::default()
            };
            progress(PlanProgress::OutlineReady {
                epics: outline.epics.len(),
                milestones: 1,
            });

            // Stage 2: one call per area, bounded parallelism.
            let stage = Stage {
                caller,
                source: &source,
                context: &context,
                outline: &outline,
                progress,
            };
            let total = outline.epics.len();
            let next = AtomicUsize::new(0);
            let completed = AtomicUsize::new(0);
            let results: Mutex<Vec<Option<Result<Area, String>>>> =
                Mutex::new((0..total).map(|_| None).collect());
            std::thread::scope(|scope| {
                for _ in 0..DEFAULT_PLAN_PARALLELISM.clamp(1, total.max(1)) {
                    scope.spawn(|| {
                        crate::prompts::with_root(options.prompt_root, || loop {
                            let idx = next.fetch_add(1, Ordering::SeqCst);
                            if idx >= total
                                || cancel.is_cancelled()
                                || crate::process_util::shutdown_requested()
                            {
                                break;
                            }
                            let epic = &outline.epics[idx];
                            progress(PlanProgress::EpicStarted {
                                index: idx + 1,
                                total,
                                epic_id: epic.id.clone(),
                                title: epic.title.trim().to_string(),
                            });
                            let result = stage.plan_area(idx);
                            let done = completed.fetch_add(1, Ordering::SeqCst) + 1;
                            if let Ok(area) = &result {
                                progress(PlanProgress::EpicDone {
                                    completed: done,
                                    total,
                                    epic_id: epic.id.clone(),
                                    slices: area.inner.len(),
                                });
                            }
                            results.lock().unwrap_or_else(|e| e.into_inner())[idx] = Some(result);
                        })
                    });
                }
            });
            if cancel.is_cancelled() {
                return Err(PlanGenError::Cancelled);
            }
            let mut areas: Vec<Area> = Vec::with_capacity(total);
            let mut failed: Vec<String> = Vec::new();
            for (idx, result) in results
                .into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .into_iter()
                .enumerate()
            {
                let epic = &outline.epics[idx];
                match result {
                    Some(Ok(area)) => areas.push(area),
                    Some(Err(err)) => {
                        failed.push(format!("{} ({}): {err}", epic.id, epic.title.trim()))
                    }
                    None => {
                        failed.push(format!("{} ({}): interrupted", epic.id, epic.title.trim()))
                    }
                }
            }
            if !failed.is_empty() {
                return Err(PlanGenError::Epics(failed));
            }

            // Stage 3: a test merge into the existing plan; what is fatal there goes back to the
            // areas it names, once. A scoped increment is also checked against its scope's files.
            let scope_files = crate::scope::load_all(root);
            let mut round = 0;
            let (tickets, merged) = loop {
                let (tickets, ids) = new_tickets(dag, &outline, &areas, &execution_model);
                let patch = IncrementPatch {
                    milestone_label: label.clone(),
                    scope: req.scope.clone(),
                    tickets: tickets.clone(),
                    ..IncrementPatch::default()
                };
                match merge_increment_scoped(dag, &patch, &scope_files) {
                    Ok(merged) => break (tickets, merged),
                    Err(_) if cancel.is_cancelled() => return Err(PlanGenError::Cancelled),
                    Err(err) if round == 0 => {
                        round += 1;
                        let findings = merge_findings(&err);
                        let named: Vec<usize> = (0..areas.len())
                            .filter(|&i| {
                                findings
                                    .iter()
                                    .any(|f| ids[i].iter().any(|id| id == &f.subject))
                            })
                            .collect();
                        let affected: Vec<usize> = if named.is_empty() {
                            (0..areas.len()).collect()
                        } else {
                            named
                        };
                        for idx in affected {
                            let epic_label = format!("epic:{}", outline.epics[idx].id);
                            let slices = areas[idx].full();
                            let repaired = stage.finish_area(idx, slices, &findings, &epic_label);
                            if let Ok(area) = repaired {
                                areas[idx] = area;
                            }
                        }
                    }
                    Err(err) => {
                        return Err(PlanGenError::Other(lint_text(
                            "increment_merge_failed",
                            &[("err", err.to_string())],
                        )))
                    }
                }
            };
            for area in &areas {
                warnings.extend(area.remaining.iter().cloned());
            }
            let new_ids: Vec<String> = tickets.iter().map(|t| t.id.clone()).collect();
            for finding in lint_increment(&merged, &new_ids) {
                if !warnings.contains(&finding) {
                    warnings.push(finding);
                }
            }

            if cancel.is_cancelled() {
                return Err(PlanGenError::Cancelled);
            }
            // The specification section, from its own prompt.
            let spec_prompt = context.spec_prompt(&source, &label, &tickets);
            let spec_addendum = match caller.call_parsed("spec", &spec_prompt, |text| {
                let value = extract_json_with_key(text, "spec_addendum")
                    .ok_or_else(|| "the reply holds no `spec_addendum`".to_string())?;
                match value.get("spec_addendum").and_then(|v| v.as_str()) {
                    Some(text) if !text.trim().is_empty() => Ok(text.trim().to_string()),
                    _ => Err("`spec_addendum` is empty".to_string()),
                }
            }) {
                Ok(text) => text,
                Err(err) => {
                    warnings.push(LintFinding::new(
                        "increment_spec_fallback",
                        "plan",
                        lint_text("increment_spec_fallback", &[("err", err)]),
                    ));
                    req.description.trim().to_string()
                }
            };

            // The cost of the new work only.
            let budget_estimate = config.budget_enabled().then(|| {
                let mut only = merged.clone();
                only.tickets.retain(|t| new_ids.contains(&t.id));
                for ticket in &mut only.tickets {
                    ticket.depends_on.retain(|d| new_ids.contains(d));
                }
                only.milestones = merged.milestones.last().cloned().into_iter().collect();
                let defaults = crate::budget::Defaults::load(&source.root);
                let prices = crate::pricing::PriceBook::load(
                    &source.root,
                    config,
                    crate::pricing::Refresh::CacheOnly,
                    &crate::pricing::Env::for_user(),
                );
                crate::budget::baseline_estimate_priced(
                    root,
                    &only,
                    &defaults,
                    Some(outline.epics.len()),
                    Some(config),
                    Some(&prices),
                )
            });

            progress(PlanProgress::Merged {
                slices: tickets.len(),
                milestones: 1,
                warnings: warnings.len(),
            });
            let mut plan = IncrementPlan::new(IncrementPatch {
                milestone_label: label,
                scope: req.scope.clone(),
                tickets,
                spec_addendum,
                ..IncrementPatch::default()
            });
            plan.proposals = crate::decisions::Proposals::from_planner(
                &increment.verification_checks,
                &increment.edge_case_questions,
            );
            plan.budget_estimate = budget_estimate;
            plan.warnings = warnings;
            Ok(plan)
        },
    );
    let mut plan = result?;
    // Area calls run in parallel and finish in any order; list them in a fixed order
    // (outline, areas, spec) so the same plan always reads and serialises the same.
    let mut calls = calls;
    calls.sort_by_key(|c| call_rank(&c.label));
    plan.planning_calls = calls;
    Ok(plan)
}

fn call_rank(label: &str) -> (u8, String) {
    let stage = if label.starts_with("outline") {
        0
    } else if label.starts_with("epic:") {
        1
    } else if label.starts_with("spec") {
        3
    } else {
        2
    };
    (stage, label.to_string())
}
