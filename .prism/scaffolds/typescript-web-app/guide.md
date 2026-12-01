# typescript-web-app

Vanilla TypeScript + Vite, no UI framework (add one in a skeleton slice only if the brief needs it). Pinned: vite 6.4.6, typescript 5.9.3, @playwright/test 1.65.1, @types/node 22.19.0 (exact versions in `package.json`; `package-lock.json` is committed).

- Registration is automatic: `ui/src/registry.ts` finds every `ui/src/features/*/index.ts` that exports `feature` (id, title, mount). A new capability is a new folder; no shell file changes, so feature slices never touch `index.html`, `main.ts` or `registry.ts`.
- `index.html` + `ui/src/main.ts`: the shell (a nav button per feature, `data-testid="nav-<id>"`). `harness.html` + `ui/src/harness.ts`: the component harness, mounts ONE feature alone at `/harness.html?feature=<id>`.
- `e2e/shell.spec.ts` checks every feature folder shows up in the shell and mounts in the harness. Add `e2e/<feature>.spec.ts` per feature using stable `data-testid` attributes.
- Gates: `npm install` (cheap when nothing changed, and it picks up packages another slice added), `npm run build` (tsc strict + vite build), `npm run e2e`. The Playwright config starts the Vite dev server itself.
- Dependencies added by a slice go in `package.json`; after a merge re-run the install so the checkout matches the lock file.
- Playwright needs a Chromium installed once per computer (`npx playwright install chromium`), declared as a prerequisite.
- The merge gate scans `e2e/**` for fakes of the app's own backend (`fake backend`, `mock backend`, `vi.mock(`, `jest.mock(`); a match fails the gate. Fake only what lies outside the project.
