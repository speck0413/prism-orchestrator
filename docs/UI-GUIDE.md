# PRISM — Facet UI Shell Reference Guide

- **Vertical Chrome Budget:** `<= 120 px` at `1280x800`
  - Title bar: `28–32 px` (centered Command/Search Palette `~440 px`: `Ctrl+P` primary, `Ctrl+K` mirrored backup)
  - Ribbon / View tabs: `22–24 px`
  - Single-row Icon Command Bar: `48 px` (small group labels underneath; no large Word-style buttons)
  - Accent Status Bar: `22 px`
- **Left Regions:** `44–48 px` Activity Bar (Settings pinned at bottom; `Ctrl+B` toggles side panel) + resizable `232–252 px` Side Panel (`EXPLORER` with `OUTLINE` beneath it).
- **Single-Source Navigation:** Workspaces live exclusively in the left Side Panel. Top `26 px` tabs are reserved strictly for open files and views (`Kanban`, `Gantt`, `Vertical Slices Matrix`, `PRD`, code files).
- **On-Demand Right Inspector:** `250–272 px`, shown ONLY when an item is selected.
- **Themes:** Equal Light and VS Code Dark+ parity (`#1e1e1e` content, `#252526` panels/ribbon/inspector, `#333333` activity bar, `#007acc` status bar, `#cccccc` text, `#3c3c3c` borders, `#264f78` selection).
- **Typography & Density:** MUI + `@mui/icons-material`, `4 px` spacing grid, `28–32 px` controls, `20–24 px` rows, `>= 12 px` text, sentence-case labels, visible focus rings, WCAG 2.1 AA.
- **Gantt View:** Orthogonal 90-degree right-angle elbow connectors only (no diagonal lines).
- **Dialogs, menus and popovers:** styled once in the theme (`facetTheme.ts`), never per component. No MUI elevation overlay (`backgroundImage: none` on every Paper). Surface = the panel colour with a `1 px` border in the border colour; a slightly distinct title bar (`titleBarBg`) holds the dialog title; content and actions use `16 x 24 px` / `10 x 24 px` padding. Groups inside a dialog keep the same surface and only add a subtle border (no darker or lighter inset fill). Inputs and selects use `inputBg` with the border colour and a `focusRing` outline on focus. Text must meet WCAG AA on its background in both themes (use `errorText` and `focusRing` rather than raw `#f48771` / `accent` for text on panels).
- **Agent Chat:** the view tab, title and copy say "Agent Chat" (internal ids, test ids and the `prism board` CLI keep the `board` name).
- **Usage panel:** cost first. The summary reads "Cost so far: $X · N tokens · M agent runs", the status bar leads with cost, and each table orders columns Cost, Share of cost (bar and percentage are shares of cost), Tokens, Runs, Avg per run, sorted by cost.
