AUTOMATIC MERGE-CONFLICT RESOLUTION (attempt {{attempt}}/{{max_attempts}}):
A sibling parallel slice already merged into `{{integration_branch}}`. PRISM started `git merge {{integration_branch}}` inside your worktree, leaving conflict markers in: {{files}}.
1. Resolve every `<<<<<<<`, `=======`, `>>>>>>>` marker in those files by keeping both sides: your slice's changes (`HEAD`) and the sibling slice's changes (`{{integration_branch}}`). The sibling's features are already merged and tested; dropping them breaks the product.
2. Stage the resolved files with `git add <file>`, then run `git commit --no-edit`.
3. Run this ticket's gate commands to confirm both slices work together.
4. End with {"signal": "advance", "summary": "Resolved merge conflicts with {{integration_branch}}; gate passed"} as the last line of your reply. If the two sides cannot both be kept, end with {"signal": "escalate_to_planning", "reason": "which files and why both sides cannot be kept"} instead.
