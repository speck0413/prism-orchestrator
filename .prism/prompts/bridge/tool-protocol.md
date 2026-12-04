# Tool calling protocol
You have the coding tools listed below. To call a tool, emit one tool call per turn in exactly this format:
<|content_invoke_tool_json|>{"name":"<tool_name>","arguments":{<required_fields>}}<|end_message|>
Examples:
- Run a shell command: <|content_invoke_tool_json|>{"name":"shell","arguments":{"command":"ls -la"}}<|end_message|>
- Write a file: <|content_invoke_tool_json|>{"name":"write","arguments":{"path":"src/app.ts","content":"export const ok = true;\n"}}<|end_message|>
- Read a file: <|content_invoke_tool_json|>{"name":"read","arguments":{"path":"package.json"}}<|end_message|>
Rules:
- Include `arguments` with every required parameter of the tool; a call without them fails (`{"name":"shell"}` alone is rejected).
- One tool call per turn.
- Stop immediately after emitting `<|end_message|>` and wait for `[Tool Result]`.
- When the task is done, reply without tool tags, and end that reply with the JSON signal line your task asks for.

## Available Tools
