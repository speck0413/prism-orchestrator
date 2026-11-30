Layers: {{layers}} (output layers: {{output_layers}})
{{#each milestones}}
Milestone {{id}} ({{version}}): requires {{requires}}{{#if passed}} — passed{{/if}}
{{/each}}
{{#each tickets}}
- {{id}} [{{status}}{{#if human}}, human{{/if}}] milestone {{milestone}} deps {{deps}} — {{title}}
{{/each}}
{{#if more_tickets}}
({{more_tickets}} more tickets not shown)
{{/if}}
