Waiting for your approval: '{{gate.label}}' for {{ticket.id}} ({{ticket.title}}).{{#if description}}
{{description}}{{/if}}{{#if worktree}} The work is in `{{worktree}}`.{{/if}}{{#if work}}
Work so far: {{work}}{{/if}}
Approve: `prism ticket approve {{ticket.id}} [--note "..."]`. Reject: `prism ticket reject {{ticket.id}} --note "what to change"`{{#if reject_route}} (sends the ticket back to '{{reject_route}}' with your note){{/if}}.