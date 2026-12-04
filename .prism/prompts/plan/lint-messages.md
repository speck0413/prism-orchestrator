# Wording of the plan lint findings, one `code: text` per line (`\n` is a line break). A code
# without a line here is shown as the bare code. `code.2` is a second wording of the same code.
too_many_acceptance_criteria: has {{count}} acceptance criteria; the limit is {{MAX_ACCEPTANCE_CRITERIA}}. Split it into smaller slices.
no_acceptance_criteria: has no acceptance criteria; give 1 to 3 checks that an end-to-end test can verify.
no_owned_paths: lists no owned_paths; name the files or directories it creates or modifies.
missing_slice_gate: other slices carry their own `gate_commands` but this one has none; its review step falls back to the full gate.
overlapping_owned_paths: {{a}} and {{b}} can run at the same time but both own `{{pa}}`{{more_paths}}; make one depend on the other or separate their files.
milestone_too_large: milestone {{milestone_id}} has {{count}} slices; the limit is {{MAX_SLICES_PER_MILESTONE}}. Split it into smaller demoable milestones.
missing_gate_commands: no gate commands were given; nothing would check a slice before it is merged.
no_source_roots: `conventions.source_roots` is empty; name every directory that may hold source or tests (use "." only for a project whose files live at the top level). Every capability area is planned separately and needs the same layout.
incomplete_prerequisite: every prerequisite needs a `name` and a `check` command that exits 0 when it is installed.
missing_gate_commands.2: `gate_commands` is empty; give the build/static check and the end-to-end test command of your stack.
missing_launch_commands: `launch_config` needs a `stable` and an `experimental` command for your stack.
missing_stack_justification: `stack_justification` is empty; say in two to four sentences why this stack fits the request.
unknown_milestone: epic {{epic_id}} names milestone `{{milestone_id}}`, which is not in `milestones`.
unknown_dependency: epic {{epic_id}} depends on `{{dep}}`, which is not another epic.
dependency_cycle: the epics depend on each other in a cycle; an epic may only depend on epics that can be finished before it.
no_slices: the answer holds no slices; every capability area needs at least one.
path_outside_roots: owned path `{{path}}` is not under a declared source root ({{roots}}); move it under one of them.
missing_slice_gate.2: other slices carry their own `gate_commands` but this one has none; give them for every slice or for none.
unknown_prerequisite: `requires` names `{{name}}`, which is not one of the plan's prerequisites ({{prerequisites}}).
unknown_layer: names layer `{{layer}}`; use the exact names: {{layers}}.
unknown_output_layer: `output_layers` names `{{layer}}`, which is not one of `architectural_layers`; copy the user-facing layer's name exactly: {{layers}}.
unknown_output_layer.empty: `output_layers` is empty; list the layer the user or caller reaches, copied exactly from: {{layers}}.
unknown_output_layer.2: `output_layers` named layers that are not in `architectural_layers`; PRISM kept: {{kept}}.
not_vertical: reaches no user-facing layer (a preference, not an error): prefer slices that include one of: {{layers}}.
spans_domains: owns files of more than one domain ({{domains}}); a slice stays inside one domain. Split it into one slice per domain.
unknown_flow: names the flow `{{flow}}`, which is not configured; leave `flow` out or use a configured flow.
owns_waivers: owns the reviewer's waiver folder `.prism/waivers`; no slice may own it. Remove that path.
single_layer: lives entirely in the {{layer}} layer; every slice must span at least two layers (one of: {{layers}}). Add the layer it connects to.
unknown_dependency.2: depends on `epic:{{other}}`, but this capability area may only build on: {{allowed}}.
unknown_dependency.3: depends on `{{dep}}`, which is not the key of another slice in this answer.
dependency_cycle.2: the slices depend on each other in a cycle.
overlapping_owned_paths.2: slices `{{first}}` and `{{second}}` can run at the same time but both own `{{pa}}`; make one depend on the other or separate their files.
milestone_too_large.2: this capability area alone has {{count}} slices; a milestone holds at most {{MAX_SLICES_PER_MILESTONE}}. Check that every slice is really needed for the scope.
dependency_cycle.3: the capability areas depended on each other in a cycle; PRISM kept only the dependencies on earlier areas.
repair_rejected: the planner's repair named an unknown slice (`{{ticket}}` depends on `{{on}}`); ignored.
repair_rejected.2: the planner's repair (`{{ticket}}` depends on `{{on}}`) would create a dependency cycle; ignored.
repair_rejected.3: the planner's new milestones did not hold every slice exactly once; the original milestones were kept.
repair_rejected.4: the planner's repair of the merged plan could not be used: {{err}}
shared_file_not_owned: names the shared file `{{path}}` but does not list it in owned_paths; add it to owned_paths (or leave the file out of the slice).
shared_file_unordered: {{a}} and {{b}} both own the shared file `{{path}}` but neither depends on the other; make one depend on the other so they never edit it at the same time.
shared_file_hot_spot: owns the shared file `{{path}}` but is a {{kind}} slice; only the skeleton and integration slices may own shared hot-spot files. Move the file out of its owned_paths and let an integration slice register or wire it, or make the skeleton create the registration point so this slice never touches it.
integration_missing_component: integration slice {{a}} wires in component slice {{b}} but does not depend on it (directly or through other slices); add the dependency or remove {{b}} from `integrates`.
critical_path_too_long: the longest dependency chain is {{path_len}} of {{slice_count}} slices (limit {{limit_percent}}%), average wave width {{wave_width}}; the plan runs almost one slice at a time. Restructure it: give each component its own files so components do not depend on each other, drop dependencies that only exist to share a file, and batch the wiring into a few integration slices.
no_dependencies_overlapping: the {{count}} slices depend on nothing but the skeleton, yet every one touches paths that overlap another slice's; they cannot run together safely. Separate their files (one module or component each) and order the wiring through integration slices.
repair_rejected.5: the planner's restructuring of `{{ticket}}` named an unknown slice or would create a dependency cycle; ignored.
scaffold_reason_missing: `scaffold` is missing; set `scaffold.id` to the id of one of the listed scaffolds, or to `none` with a one-sentence `scaffold.reason`.
unknown_scaffold: {{problem}} Choose one of the listed ids, or `none` with a reason.
scaffold_parameters: the scaffold parameters are not valid: {{problem}}
scaffold_conflict: `{{key}}` is {{what}}. The scaffold's value is the plan's default: drop yours, or keep it and justify it under `scaffold.overrides.{{key}}`.
scaffold_dropped: the planner's scaffold could not be used and was left out, so the project starts without one: {{problems}}
decisions_not_sliced: the planner could not carry the confirmed checks and decisions into the slices' acceptance criteria ({{err}}); they are kept in the specification and listed for the release walkthrough.
import_missing_harness: the project has no end-to-end test that drives the real app, so nothing could verify a change the way a user would. The FIRST epic must build that harness (one thin end-to-end test through an existing flow of the real app); the requested changes follow it.
scaffold_test_conflict: its text asks for behaviour about an `{{word}}` command or argument, but the scaffold's own test `{{test}}` in `{{file}}` asserts that as an error. Either keep the scaffold's behaviour (change the text), or put `{{file}}` in this slice's owned_paths and say in a criterion that the test is changed.
unknown_dependency.4: depends on `{{dep}}`, which is neither the key of another slice in this answer nor the id of an existing ticket; use an id exactly as it appears in the existing plan, or leave the dependency out.
increment_merge_failed: the increment does not fit the existing plan: {{err}}
increment_spec_fallback: the planner's specification section could not be used ({{err}}); the change request was recorded in its place.
owned_outside_scope: owns {{paths}}, which lies outside the paths scope `{{scope}}` may change ({{change}}); keep every owned path inside them, or leave the file out of the slice.
