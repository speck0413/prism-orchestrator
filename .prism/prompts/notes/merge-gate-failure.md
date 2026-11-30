MERGE GATE FAILURE ({{failures}}/{{max_failures}}): PRISM merged `{{integration_branch}}` into this worktree (already committed) and ran the merge gate itself. `{{command}}` failed. Every test that passes on `{{integration_branch}}` must still pass after your slice merges; a failure here is caused by this slice unless you prove otherwise by running the same command on `{{integration_branch}}` alone. Fix the cause without weakening or deleting tests (that would hide the regression), then advance.

Failing output (tail):
{{output}}