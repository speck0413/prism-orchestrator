# rust-tauri-app

Cargo workspace + Vite/TypeScript UI, all at the project root. Pinned: tauri =2.13.0, tauri-build =2.8.0, @tauri-apps/api 2.13.0, vite 6.4.6, typescript 5.9.3, @playwright/test 1.65.1, @types/node 22.19.0 (exact versions in `Cargo.toml`/`package.json`; `Cargo.lock` and `package-lock.json` are committed). Tested with Rust 1.93 and Node 22.

Backend (`crates/`, `src-tauri/`)
- `crates/core`: the `Feature` trait (`id`, `call(command, args)`) and `Registry`. No UI, no I/O.
- `crates/feature-<slug>`: one crate per capability, implementing `Feature` and exporting `register(&mut Registry)`. Its own tests are in its `tests/` (the component harness: public API only). A feature slice edits only its own crate.
- `crates/registry`: the ONE module list. `Cargo.toml` and `src/lib.rs` already list every planned area; only an integration slice adds a new capability area there.
- `src-tauri`: the thin app crate. Two commands (`list_features`, `call_feature`) route every call through the registry, so a feature never adds a Tauri command or edits the shell. `src-tauri/build.rs` creates `dist/` when it is missing and the UI is built first (see below).

UI (`ui/src/`, `e2e/`)
- `ui/src/registry.ts` discovers every `ui/src/features/*/index.ts` that exports `feature`; a new capability is a new folder, no shell file changes. `ui/src/api.ts` is the only place that talks to Tauri (`callFeature`).
- `index.html` + `ui/src/main.ts`: the shell{{#if design_kit}} (see UI below){{else}} (`data-testid="nav-<id>"`){{/if}}. `harness.html` + `ui/src/harness.ts`: the component harness, one feature alone at `/harness.html?feature=<id>`.
- Two kinds of UI tests, both driven by `npm run e2e`:
  - `e2e/app/*.spec.ts` test the REAL app: `scripts/e2e-app.mjs` builds the binary with the UI embedded (`cargo build -p <app> --features tauri/custom-protocol`), starts `tauri-driver` (WebKitWebDriver on Linux) inside Xvfb and runs the specs through WebDriver (`e2e/app/native.ts`: `launch`, `click`, `text`, `waitForText`, `isDisplayed`, `resize`, by `data-testid`). Nothing is mocked: the window, Tauri IPC and the Rust registry are real. `e2e/app/shell.spec.ts` checks every feature folder shows up in the app and its backend answers. Add `e2e/app/<slug>.spec.ts` per feature. Run on Linux; it needs `tauri-driver`, `WebKitWebDriver` and `xvfb-run` (prerequisites).
  - `e2e/component/*.spec.ts` (Playwright, Chromium against the Vite dev server) are the component harness: one feature's UI alone at `/harness.html?feature=<id>` with `e2e/component/support.ts` standing in for the backend. Use it for component slices, never as the end-to-end proof of the app.

Real-app proof (PRISM checks these itself; none can be argued past)
- The merge gate scans `e2e/app/**` for fakes of the backend (`__TAURI_INTERNALS__`, `mockIPC`, `window.__TAURI__ =`, `vi.mock('@tauri-apps`, `fake backend`); a match fails the gate. A fake belongs in `e2e/component/` only.
- At every milestone PRISM runs `scripts/app-smoke.sh` (the real binary in Xvfb on a private D-Bus session, screenshot with ffmpeg or `import`) and fails the milestone when the picture is missing or blank. The app sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` itself on Linux (WebKitGTK's DMA-BUF renderer otherwise leaves the window blank or hangs it under Xvfb): a window that "hangs on this machine" is fixed, not replaced by a browser test.
- If the real app cannot be driven, emit `blocked` with `"kind": "environment"` or `escalate_to_planning`; never swap in another harness.

Build order and stale installs
- `tauri::generate_context!()` fails at compile time when `dist/` is missing, so every cargo command needs the frontend built first. The setup commands run `npm install` then `npm run build`, and the gate list starts with the same two steps, before any cargo command.
- A slice that adds an npm or cargo dependency makes other checkouts stale once it is merged. The gate runs `npm install` first (cheap when nothing changed) so the checkout matches `package-lock.json`; cargo fetches by itself.
- The first Tauri compile takes minutes; later ones are incremental.
{{#if design_kit}}

UI
{{#if design_prism_guide}}- Design: `docs/ui-guide.md` (rules `UI-01` to `UI-106`; markdown surfaces: `docs/ui-guide-markdown.md`). Read its Quick card before writing UI.
{{else}}- Design: the project's own guide (`[design] system` in `prism.config.toml`); PRISM's tokens and style check are still here, and `docs/ui-guide.md` is not copied.
{{/if}}- `ui/src/theme/` holds the tokens (`tokens.css`, `tokens.ts`) and the shared classes (`base.css`); `ui/src/shell/` is the shell (`SHELL` in `ui/src/app.config.ts`: {{shell}}), the command registry (`commands.ts`), the More sheet and palette (`sheet.ts`) and the state helpers (`states.ts`: `emptyState`, `loadingState`, `inlineError`, `toast`, `busy`). `ui/src/main.ts` and `ui/src/harness.ts` import the theme and call `initTheme()`. These are shared files: a feature slice never edits them.
- The shell: wide windows show the app bar (and, for `workspace`, the command row with Ctrl+K palette); below 600 px a 48 px top bar and a 56 px bottom bar take over (sections for `simple` and `data`; up to four `phone: 'bar'` commands plus More for `workspace`), and the More sheet lists every command. Section controls keep `data-testid` `nav-<id>` (wide) and `bar-<id>` (phone); a workspace shows `nav-<id>` under its `View` tab (`tab-view`). The window may shrink to 320 x 480 (`minWidth`, `minHeight` in `src-tauri/tauri.conf.json`).
- A feature adds UI only in its own folder: its `index.ts` (`mount`, optional `icon`, optional `commands` made with `defineCommand`), its own stylesheet with class names that start with its id, built from the `p-` classes and `--prism-*` tokens. Its backend line is a `p-chip` with `data-status`.
- The app's own colour: `ACCENT` in `ui/src/theme/tokens.ts`, nowhere else.
- Gate: `node scripts/check-ui-style.mjs` (colour literals, font sizes under 12 px, inline colours, outside assets) and the component `layout` and `theme` specs (`e2e/component/layout.spec.ts`, `e2e/component/theme.spec.ts`: 1280, 390 and 320 px, light and dark, with the stand-in backend, so a layout check and not a proof of the real app); a finding names its rule.
- Phone width: `npm run dev` serves the app at http://127.0.0.1:4173; open it with Playwright at 390 x 844 with touch (`PHONE` in `e2e/support/viewports.ts`, with `mockTauri` from `e2e/component/support.ts`). The component Playwright config reads `E2E_PORT=<n>` to start its dev server on another port when 4173 is taken. Real app at phone width: `resize(390, 844)` from `e2e/app/native.ts`.
{{/if}}
