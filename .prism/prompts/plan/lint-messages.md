# Wording of the plan lint findings, one `code: text` per line (`\n` is a line break). A code
# without a line here is shown as the bare code. `code.2` is a second wording of the same code.
too_many_acceptance_criteria: has {{a0}} acceptance criteria; the limit is {{MAX_ACCEPTANCE_CRITERIA}}. Split it into smaller slices.
no_acceptance_criteria: has no acceptance criteria; give 1 to 3 checks that an end-to-end test can verify.
no_owned_paths: lists no owned_paths; name the files or directories it creates or modifies.
missing_slice_gate: other slices carry their own `gate_commands` but this one has none; its review step falls back to the full gate.
overlapping_owned_paths: {{a}} and {{b}} can run at the same time but both own `{{pa}}`{{a0}}; make one depend on the other or separate their files.
milestone_too_large: milestone {{a0}} has {{a1}} slices; the limit is {{MAX_SLICES_PER_MILESTONE}}. Split it into smaller demoable milestones.
missing_gate_commands: no gate commands were given; nothing would check a slice before it is merged.
no_source_roots: `conventions.source_roots` is empty; name every directory that may hold source or tests (use "." only for a project whose files live at the top level). Every capability area is planned separately and needs the same layout.
incomplete_prerequisite: every prerequisite needs a `name` and a `check` command that exits 0 when it is installed.
missing_gate_commands.2: `gate_commands` is empty; give the build/static check and the end-to-end test command of your stack.
missing_launch_commands: `launch_config` needs a `stable` and an `experimental` command for your stack.
missing_stack_justification: `stack_justification` is empty; say in two to four sentences why this stack fits the request.
unknown_milestone: epic {{a0}} names milestone `{{a1}}`, which is not in `milestones`.
unknown_dependency: epic {{a0}} depends on `{{dep}}`, which is not another epic.
dependency_cycle: the epics depend on each other in a cycle; an epic may only depend on epics that can be finished before it.
no_slices: the answer holds no slices; every capability area needs at least one.
path_outside_roots: owned path `{{path}}` is not under a declared source root ({{a0}}); move it under one of them.
missing_slice_gate.2: other slices carry their own `gate_commands` but this one has none; give them for every slice or for none.
unknown_prerequisite: `requires` names `{{name}}`, which is not one of the plan's prerequisites ({{a0}}).
unknown_layer: names layer `{{layer}}`; use the exact names: {{a0}}.
not_vertical: reaches no output layer; every slice must include one of: {{a0}}.
unknown_dependency.2: depends on `epic:{{other}}`, but this capability area may only build on: {{a0}}.
unknown_dependency.3: depends on `{{dep}}`, which is not the key of another slice in this answer.
dependency_cycle.2: the slices depend on each other in a cycle.
overlapping_owned_paths.2: slices `{{a0}}` and `{{a1}}` can run at the same time but both own `{{pa}}`; make one depend on the other or separate their files.
milestone_too_large.2: this capability area alone has {{a0}} slices; a milestone holds at most {{MAX_SLICES_PER_MILESTONE}}. Check that every slice is really needed for the scope.
dependency_cycle.3: the capability areas depended on each other in a cycle; PRISM kept only the dependencies on earlier areas.
repair_rejected: the planner's repair named an unknown slice (`{{ticket}}` depends on `{{on}}`); ignored.
repair_rejected.2: the planner's repair (`{{ticket}}` depends on `{{on}}`) would create a dependency cycle; ignored.
repair_rejected.3: the planner's new milestones did not hold every slice exactly once; the original milestones were kept.
repair_rejected.4: the planner's repair of the merged plan could not be used: {{err}}
shared_file_not_owned: names the shared file `{{path}}` but does not list it in owned_paths; add it to owned_paths (or leave the file out of the slice).
shared_file_unordered: {{a}} and {{b}} both own the shared file `{{path}}` but neither depends on the other; make one depend on the other so they never edit it at the same time.
