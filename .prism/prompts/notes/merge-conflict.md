AUTOMATIC MERGE-CONFLICT RESOLUTION (attempt {{attempt}}/{{max_attempts}}):
A sibling parallel slice already merged into `{{integration_branch}}`. PRISM started `git merge {{integration_branch}}` inside your isolated worktree, leaving conflict markers in: {{files}}.
Required steps:
1. Inspect each conflicted file ({{files}}) and resolve ALL `<<<<<<<`, `=======`, `>>>>>>>` markers by COMBINING and PRESERVING BOTH your slice's changes (`HEAD`) AND the already-merged sibling slice's changes (`{{integration_branch}}`). Never delete the sibling slice's features: they are already merged and tested, and dropping them breaks the product.
2. Stage the resolved files and complete the merge commit (`git add <files> && git commit --no-edit`).
3. Run the project's typecheck, unit tests, and build to confirm both slices integrate cleanly with zero errors.
4. Emit `{"signal": "advance", "summary": "Resolved merge conflicts with {{integration_branch}} and verified tests/build"}`.