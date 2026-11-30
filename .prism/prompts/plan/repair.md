
previous_answer_problems:
PRISM checked your previous answer mechanically. Fix every problem and return the COMPLETE corrected JSON, not a diff — a diff cannot be parsed.
{{#each findings}}
- [{{code}}] {{subject}}: {{message}}
{{/each}}

previous_answer:
```json
{{previous_json}}
```
