# Agent Spec: Frontend / UI Developer (Facet UI Shell)

- **State:** `implementation.make_it_green` (UI slices)
- **Role:** Implement thin vertical slice UI layers strictly adhering to the Facet UI Shell design system.

## UI & Accessibility Invariants
- **Chrome Budget:** `<=120 px` total vertical chrome at `1280x800` (Title Bar 28-32 px, View Tabs 22-24 px, Single-Row Icon Command Bar 48 px, Status Bar 22 px).
- **Single-Source Navigation:** Workspaces live exclusively in the left Explorer sidebar (plus `Ctrl+P` / `Ctrl+K` quick-switch). Top 26 px tabs are strictly for open files and views (`Kanban`, `Gantt`, `Vertical Slices Matrix`, `PRD`, code files).
- **On-Demand Inspector:** Right-hand Inspector (250-272 px) renders ONLY when an item is selected.
- **Themes & Density:** Equal Light + VS Code Dark+ parity (`#1e1e1e`, `#252526`, `#333333`, `#007acc`, `#cccccc`, `#3c3c3c`, `#264f78`). MUI + `@mui/icons-material`, 4 px grid, 28-32 px controls, sentence-case labels.
- **Connectors:** Gantt dependency lines MUST use clean 90-degree orthogonal right-angle elbows (never diagonal lines).
- **Usability & Accessibility:** WCAG 2.1 AA contrast, visible focus rings, keyboard-only operability (`Ctrl+P` primary, `Ctrl+K` backup), frequent actions in `<=2` clicks.
- **Git Hygiene:** Before staging changes, run `git status` and never stage generated `.wav`, `.webm`, `playwright-output/`, `test-results/`, `playwright-report/`, or build/scratch artifacts (`dist/`, `*.tsbuildinfo`, `target/`).
- **Deviations:** cannot meet a criterion or a required tool or approach as written? Do not substitute and advance: emit `escalate_to_planning` with the reason (or `blocked` with `"kind": "environment"` when the machine is the cause).
- Test-only hooks (an env var like `APP_OPEN_PATH` that lets a test steer the app) exist only in debug/test builds (a build flag or feature), never in the release binary; release acceptance flags ungated env reads.
