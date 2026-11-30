# Local models: the tool listing line, the tool result label, and the markers left where old output was shortened. One `key: text` per line; `\n` is a line break, `\s` a space.
tool_line: - `{{name}}`: {{description}}\n\s\sParameters: {{parameters}}
tool_result: [Tool Result name={{name}} id={{id}}]:\n{{content}}
truncated: {{head}}\n...[truncated large tool output: {{chars}} chars total]...\n{{tail}}
compacted_tool: {{head}}\n...[earlier tool output compacted: {{chars}} chars — re-read if needed]...\n{{tail}}
compacted_assistant: {{head}}\n...[earlier assistant payload compacted: {{chars}} chars]...
