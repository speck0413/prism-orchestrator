MERGE GATE FAILURE ({{failures}}/{{max_failures}}): PRISM merged `{{integration_branch}}` into this worktree (already committed) and ran the merge gate itself. `{{command}}` failed. PRISM's check of `{{integration_branch}}` alone did not show this failure, so this slice is the cause. Fix the cause in your own code, then advance. Never edit, skip, weaken or delete a test outside your owned paths to get green; if the failing tests are in files you do not own and your code cannot be the cause, emit `blocked` with `"kind": "environment"` and stop.

Failing output (tail):
{{output}}