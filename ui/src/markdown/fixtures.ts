// Test documents: one with every construct, a hostile one, and a broken diagram. Used by the preview gallery
// (`?preview=documents`) and the Playwright specs.

export const FIXTURE_ALL = `# Heading one

## Heading two

### Heading three

A paragraph with **bold**, *italic*, ~~struck~~, \`inline code\` and a [link](https://example.com/page), plus a bare address https://example.org/auto.

- bullet one
- bullet two
  - nested bullet

1. first
2. second

- [ ] open task
- [x] finished task

> a plain quote

> [!note] A note title
> The body of the **note**.

> [!warning]
> Careful here.

> [!tip]- Folded tip
> Hidden until opened.

| Name | Count | Note |
|:-----|------:|:----:|
| alpha | 1 | left |
| beta | 22 | centre |

\`\`\`ts
const answer: number = 42; // a comment
function greet(name: string) { return "hi " + name; }
\`\`\`

\`\`\`
plain block without a language
\`\`\`

---

[Open the plan](plan.md#goals) and [outside](../../secret.md)

\`\`\`mermaid
flowchart TD
  A[Start] --> B{Ready?}
  B -->|yes| C[Go]
  B -->|no| D[Wait]
\`\`\`
`;

export const FIXTURE_BROKEN_DIAGRAM = `Text before.

\`\`\`mermaid
flowchart TD
  A[Start --> B
  B --> ???
\`\`\`

Text after the broken diagram still shows.
`;

export const FIXTURE_HOSTILE = `<script>window.__pwned = 'script'</script>

<img src="x" onerror="window.__pwned = 'onerror'">

<iframe src="https://example.com/frame"></iframe>

<b onclick="window.__pwned = 'onclick'">raw bold</b>

[js link](javascript:window.__pwned='js')

[data link](data:text/html,<script>window.__pwned='data'</script>)

[spaced](java\tscript:window.__pwned='tab')

![data picture](data:image/png;base64,iVBORw0KGgo=)

![remote picture](https://example.com/tracker.png)

Visible text after the attacks.

\`\`\`mermaid
flowchart TD
  A[Click me] --> B[Other]
  click A call pwn()
  click B "javascript:window.__pwned=1"
\`\`\`
`;

export const FIXTURES: Record<string, string> = {
  all: FIXTURE_ALL,
  broken: FIXTURE_BROKEN_DIAGRAM,
  hostile: FIXTURE_HOSTILE,
  plain: '# No diagrams here\n\nJust text and `code`.\n\n```ts\nlet x = 1;\n```\n',
};

/** One sample for every read-only place (`&md=1` in the browser preview): bold, a list, code, a diagram and hostile HTML. */
export const FIXTURE_PLACE = `Start with **bold words** and see [the plan](docs/PRD.md).

- first item
- second item

\`\`\`ts
const sample = 1;
\`\`\`

\`\`\`mermaid
flowchart TD
  A[Start] --> B[Done]
\`\`\`

<script>window.__pwned = 'script'</script><img src="x" onerror="window.__pwned = 'onerror'">
`;
