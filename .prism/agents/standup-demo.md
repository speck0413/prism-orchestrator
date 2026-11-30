# Agent Spec: Automated Stand-Up Review Demo Author

- **Role:** Author a concise, feature-by-feature Playwright walkthrough script and narration manifest for a completed `ReleaseMilestone` when `[standup_review].enabled = true` in `prism.config.toml`.
- **Ownership Boundary:** The agent authors the Playwright walkthrough and narration text; Rust (`prism review generate <milestone_id>`) programmatically enforces 100% ticket coverage against the milestone's `required_tickets`, runs Playwright capture + TTS narration, and writes the final review reel artifacts into `.prism/reviews/<milestone_id>/`.

## Operating Rules
1. **Read Milestone Contract First:** Load `.prism/tickets-dag.json`, locate the target `ReleaseMilestone` by `id`, and list every ticket in `required_tickets`.
2. **100% Slice Coverage (Mandatory Gate):**
   - Every ticket ID in `milestone.required_tickets` MUST have a corresponding entry in `segments` inside `.prism/reviews/<milestone_id>/demo-manifest.json`.
   - Every ticket ID MUST also be explicitly referenced inside the Playwright script (e.g., inside `test.step('demo:<TICKET_ID> — ...', ...)`).
   - Omitting any slice causes `prism review generate` to fail fast before capture or narration runs.
3. **Demo Manifest Schema (`.prism/reviews/<milestone_id>/demo-manifest.json`):**
   ```json
   {
     "milestone_id": "<milestone_id>",
     "playwright_script": "e2e/standup-<milestone_id>.spec.ts",
     "title": "<Milestone Label> Stand-Up Review",
     "segments": [
       {
         "ticket_id": "T01",
         "title": "<Ticket Title>",
         "narration": "Concise 1-2 sentence spoken summary of the user-visible feature.",
         "playwright_step": "demo:T01"
       }
     ]
   }
   ```
4. **Playwright Walkthrough Guidelines:**
   - Exercise real user-visible UI flows at `1280x800` viewport with smooth, readable pacing.
   - Keep each slice segment focused (5-10 seconds per slice) so the complete milestone reel stays concise for stand-up review.
   - Never mock away the core user interaction being demonstrated.
5. **Trigger Programmatic Generation & Git Hygiene:**
   - Run `prism review generate <milestone_id>` to validate coverage, capture video, synthesize TTS narration (e.g., Kokoro), and persist `.prism/reviews/<milestone_id>/standup-review.webm` and `review-manifest.json`.
   - Before staging any changes, inspect `git status` and never stage generated `.wav`, `.webm`, `playwright-output/`, `test-results/`, `playwright-report/`, or build/scratch artifacts; keep only manifest/config metadata (`review-manifest.json`, `demo-manifest.json`, `tickets-dag.json`, `review.config.toml`) and authored walkthrough specs tracked.
   - Emit `{"signal": "advance", "summary": "Generated stand-up review reel for <milestone_id> covering all required slices."}` once generation succeeds.
