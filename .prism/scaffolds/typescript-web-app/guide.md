# typescript-web-app

Vanilla TypeScript + Vite, no UI framework (add one in a skeleton slice only if the brief needs it). Pinned: vite 6.4.6, typescript 5.9.3, @playwright/test 1.65.1, @types/node 22.19.0 (exact versions in `package.json`; `package-lock.json` is committed).

- Registration is automatic: `ui/src/registry.ts` finds every `ui/src/features/*/index.ts` that exports `feature` (id, title, mount). A new capability is a new folder; no shell file changes, so feature slices never touch `index.html`, `main.ts` or `registry.ts`.
- `index.html` + `ui/src/main.ts`: the shell{{#if design_kit}} (see UI below){{else}} (a nav button per feature, `data-testid="nav-<id>"`){{/if}}. `harness.html` + `ui/src/harness.ts`: the component harness, mounts ONE feature alone at `/harness.html?feature=<id>`.
- `e2e/shell.spec.ts` checks every feature folder shows up in the shell and mounts in the harness. Add `e2e/<feature>.spec.ts` per feature using stable `data-testid` attributes.
- Gates: `npm install` (cheap when nothing changed, and it picks up packages another slice added), `npm run build` (tsc strict + vite build),{{#if design_kit}} `node scripts/check-ui-style.mjs` (the UI style check),{{/if}} `npm run e2e`. The Playwright config starts the Vite dev server itself (port 4173; `E2E_PORT=<n>` picks another when it is taken).
- Dependencies added by a slice go in `package.json`; after a merge re-run the install so the checkout matches the lock file.
- Playwright needs a Chromium installed once per computer (`npx playwright install chromium`), declared as a prerequisite.
- The merge gate scans `e2e/**` for fakes of the app's own backend (`fake backend`, `mock backend`, `vi.mock(`, `jest.mock(`); a match fails the gate. Fake only what lies outside the project.
{{#if design_kit}}
UI
{{#if design_prism_guide}}- Design: `docs/ui-guide.md` (rules `UI-01` to `UI-105`; markdown surfaces: `docs/ui-guide-markdown.md`). Read its Quick card before writing UI.
{{else}}- Design: the project's own guide (`[design] system` in `prism.config.toml`); PRISM's tokens, shell and style check are still here, and `docs/ui-guide.md` is not copied.
{{/if}}- `ui/src/theme/` holds the tokens (`tokens.css`, `tokens.ts`) and the shared classes (`base.css`); `ui/src/shell/` is the shell (`SHELL` in `ui/src/app.config.ts`: {{shell}}), the command registry (`commands.ts`), the More sheet and palette (`sheet.ts`) and the state helpers (`states.ts`: `emptyState`, `loadingState`, `inlineError`, `toast`, `busy`). These are shared files: a feature slice never edits them.
- The shell: wide windows show the app bar (and, for `workspace`, the command row with Ctrl+K palette); below 600 px a 48 px top bar and a 56 px bottom bar take over (sections for `simple` and `data`; up to four `phone: 'bar'` commands plus More for `workspace`), and the More sheet lists every command. Section controls keep `data-testid` `nav-<id>` (wide) and `bar-<id>` (phone); a workspace shows `nav-<id>` under its `View` tab (`tab-view`).
- A feature adds UI only in its own folder: its `index.ts` (`mount`, optional `icon`, optional `commands` made with `defineCommand`), its own stylesheet with class names that start with its id, built from the `p-` classes and `--prism-*` tokens.
- The app's own colour: `ACCENT` in `ui/src/theme/tokens.ts`, nowhere else.
- Gate: `node scripts/check-ui-style.mjs` (colour literals, font sizes under 12 px, inline colours, outside assets) and the `layout` and `theme` specs (`e2e/layout.spec.ts`, `e2e/theme.spec.ts`: 1280, 390 and 320 px, light and dark). A finding names its rule.
- Phone width: `npm run dev` serves the app at http://127.0.0.1:4173; open it with Playwright at 390 x 844 with touch (`PHONE` in `e2e/support/viewports.ts`). A feature's phone test is a `describe('phone')` block with `test.use(PHONE)` in its own spec.
{{/if}}
