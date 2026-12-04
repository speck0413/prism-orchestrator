import_existing_project:
- This is an EXISTING project that the user wants to continue with, not a new one. Everything below the dossier is already built and stays as it is. The plan covers ONLY the changes the user asked for.
- The project dossier was produced by reading the folder (documentation, manifests, CI files, tests, tree and recent history). Treat it as fact, ahead of anything you would guess:

{{import_dossier}}

{{#if scope.id}}
{{> plan/scope-card}}
{{/if}}
how_to_use_it:
- Write the specification as three parts: "Current state" (what exists, in at most a page: purpose, stack, structure, how it is built, run and verified, taken from the dossier; point to the documentation files instead of copying them), "Conventions" (the layout and commands above, unchanged) and "Requested changes" (every change the user asked for, with what must not break). A change the user did not ask for does not belong in it.
- Stack: the project's own. Name it as it is, say in `stack_justification` that it is the existing project's stack, and name no alternative. Never propose a rewrite or a migration unless the user asked for one.
- Scaffold: `none`. Nothing is generated before the slices run, and there is no skeleton epic and no skeleton slice.
- Conventions: use the detected `source_roots`, test location and test naming. Only `module_naming` and `shared_files` are yours to fill in, from the dossier's tree and entry points.
- Gate commands: use the detected gate (above) as given; add a command only when the documentation names one that the detected gate lacks. Setup commands: the detected ones.
- Launch config: start from the detected launch commands and the documentation's "how to run"; it must terminate by itself.
{{#if import_needs_harness}}
- This project has NO end-to-end test that drives the real app, so a change cannot be verified the way a user would. The FIRST epic builds that harness: one thin slice that adds the end-to-end test setup (the framework the project already uses, or the stack's standard one) and one test that starts the real app and walks through an existing flow of it. It never mocks or fakes the app. Every change the user asked for comes after it and depends on it.
{{else}}
- The project already has end-to-end specs that drive the real app. New slices extend them rather than add another harness.
{{/if}}
- Ask nothing that the documentation or the code answers. The checks and questions you propose (`verification_checks`, `edge_case_questions`) are only about the requested changes: what must keep working, and the real decision points of the change.
{{#if core_workflows}}
- What the user wants to change or add next: see "What it must do" above.
{{else}}
- The user did not say what to change or add: propose the most valuable next changes the documentation and code point to (open TODOs, known gaps, missing verification), keep them few, and say in the specification that they are proposed, not requested.
{{/if}}
