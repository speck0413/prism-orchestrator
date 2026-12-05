# Design systems

The UI guide that agents follow when they build or review a graphical app, plus the files that make
an app look like it. PRISM writes this folder into a workspace when it opens it, the same way it
writes prompts; a file you edit is never overwritten.

`prism/` is PRISM's own design system, the default for every app PRISM builds:

| File | What it is |
|---|---|
| `ui-guide.md` | The guide: rules `UI-01` to `UI-106`, a quick card for builders and a review section for reviewers. Prompts cite it by rule id |
| `ui-guide-markdown.md` | Rules for any markdown editing or rendering, mermaid diagrams included (`UI-98`) |
| `tokens.css`, `tokens.ts` | Every colour, size, radius and type style as `--prism-*` variables (light, dark, system) and the same values for TypeScript |
| `base.css` | Element defaults, the shell and the shared component classes |
| `check-ui-style.mjs` | The style check: colour literals, font sizes under 12 px, inline colours, outside assets, missing phone viewport, hidden focus rings |
| `shell-demo.html` | A reference page for people (the shell at wide and phone width). It is not copied into projects |

Choose the guide in `prism.config.toml`:

```toml
[design]
system = "prism"   # "prism" (this folder), "none" (no UI guidance), or a project path such as "docs/design-system.md"
phone = true       # reviews also try every screen at phone width (390 x 844, touch)
```

Edit the files here to change the house style for this workspace. Tokens in `tokens.css` and
`tokens.ts` must stay equal; `tests/design_kit.rs` in PRISM checks that for the factory copy.
