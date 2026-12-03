import { expect, test, type Page } from '@playwright/test';
import { docEditorFill, docEditorValue, expectFieldValue, fieldValue, previewPrompt } from './doc-field';
import { openProjects, openTab, openView } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { passStart } from './wizard-nav';

// Batch M8: the Prompts and role-file editors (template tags kept, placeholders beside the text, unknown tags
// underlined, compare and restore) and MarkdownField in every note box (type, format, send, Ctrl+Enter).

const FRAME = '.prism/prompts/slice/frame.md';
const BUILT_IN = '# PRISM task\n- Ticket: {{ticket.id}} — {{ticket.title}}\n\n{"signal": "advance", "summary": "..."}\n';

const themes = ['light', 'dark'] as const;

/** The title bar's toggle flips between light and dark; the shell says which one it is in. */
async function useTheme(page: Page, theme: (typeof themes)[number]) {
  const shell = page.getByTestId('facet-shell');
  await expect(shell).toBeVisible();
  if ((await shell.getAttribute('data-theme-mode')) !== theme) await page.getByTestId('theme-toggle-btn').click();
  await expect(shell).toHaveAttribute('data-theme-mode', theme);
}

async function openSettings(page: Page, theme: (typeof themes)[number] = 'light') {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/');
  await useTheme(page, theme);
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
}

async function editFrame(page: Page) {
  await gotoSection(page, 'prompts');
  await page.getByTestId('prompt-edit-slice/frame.md').click();
  const editor = page.locator(`[data-testid="doc-editor"][data-path="${FRAME}"]`);
  await expect(editor).toBeVisible();
  await expect(editor.locator('.cm-content')).toBeFocused();
  return editor;
}

for (const theme of themes) {
  test.describe(`Prompts editor (${theme})`, () => {
    test('opens in the document editor with the placeholders beside it and tags as chips', async ({ page }) => {
      await openSettings(page, theme);
      const editor = await editFrame(page);
      await expect(page.getByTestId('prompt-editor')).toBeVisible();
      await expect(editor.locator('.cm-lp-tag').first()).toBeVisible();
      await expect(editor.locator('.cm-lp-tag-unknown')).toHaveCount(0);
      for (const name of ['ticket.id', 'ticket.title', 'state.id', 'criteria']) {
        await expect(page.getByTestId(`prompt-placeholder-${name}`)).toBeVisible();
      }
      await expect(page.getByTestId('prompt-unknown-tags')).toHaveCount(0);
      // The editor is the full one: modes, saved state, the file path.
      await expect(page.getByTestId('doc-mode-live')).toHaveAttribute('aria-pressed', 'true');
      await expect(page.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
    });

    test('a tag PRISM does not know is underlined and listed; a known one is not', async ({ page }) => {
      await openSettings(page, theme);
      const editor = await editFrame(page);
      await editor.locator('.cm-content').click();
      await page.keyboard.press('Control+End');
      await page.keyboard.type('\nAsk {{bogus}} and {{ticket.id}} and {{#if criteria}}x{{/if}}\n');
      await expect(editor.locator('.cm-lp-tag-unknown')).toHaveCount(1);
      await expect(editor.locator('.cm-lp-tag-unknown')).toHaveText('{{bogus}}');
      await expect(page.getByTestId('prompt-unknown-tags')).toBeVisible();
      await expect(page.getByTestId('prompt-unknown-bogus')).toHaveText('{{bogus}}');
      await expect(page.getByTestId('prompt-unknown-ticket.id')).toHaveCount(0);
      // Fixing it clears both.
      await docEditorFill(page, 'prompt-editor', 'Ask {{ticket.id}} and {{#if criteria}}x{{/if}}\n');
      await expect(editor.locator('.cm-lp-tag-unknown')).toHaveCount(0);
      await expect(page.getByTestId('prompt-unknown-tags')).toHaveCount(0);
    });

    test('Bold over text with tags never changes a tag; Save writes exactly the editor text', async ({ page }) => {
      await openSettings(page, theme);
      const editor = await editFrame(page);
      const before = await docEditorValue(page, FRAME);
      const tagsBefore = before.match(/\{\{[^{}]*\}\}/g);
      await page.evaluate(
        (p) => (window as unknown as { __prismDocs: Record<string, { select: (...a: number[]) => void }> }).__prismDocs[p].select(2, 1, 2, 40),
        FRAME,
      );
      await page.keyboard.press('Control+b');
      const after = await docEditorValue(page, FRAME);
      expect(after).not.toBe(before);
      expect(after).toContain('**');
      expect(after.match(/\{\{[^{}]*\}\}/g)).toEqual(tagsBefore);
      // The page knows there is something to save, and Ctrl+S in the editor writes the text byte for byte.
      await expect(page.getByTestId('settings-nav-dot-prompts')).toBeVisible();
      await expect(page.getByTestId('doc-state')).toHaveAttribute('data-state', 'edited');
      await editor.locator('.cm-content').press('Control+s');
      await expect(page.getByTestId('doc-state')).toHaveAttribute('data-state', 'saved');
      expect(await previewPrompt(page, FRAME)).toBe(after);
      await expect(page.getByTestId('settings-nav-dot-prompts')).toHaveCount(0);
      await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveText('Changed by you');
    });

    test('the page Save writes an open prompt, and leaving the section keeps the unsaved text', async ({ page }) => {
      await openSettings(page, theme);
      await editFrame(page);
      await docEditorFill(page, 'prompt-editor', 'Do the {{ticket.title}} task.\n');
      await expect(page.getByTestId('settings-unsaved-bar')).toBeVisible();
      await gotoSection(page, 'window');
      await gotoSection(page, 'prompts');
      await expect.poll(() => docEditorValue(page, FRAME)).toBe('Do the {{ticket.title}} task.\n');
      await page.getByTestId('settings-save-all-btn').click();
      await expect.poll(() => previewPrompt(page, FRAME)).toBe('Do the {{ticket.title}} task.\n');
      await expect(page.getByTestId('settings-unsaved-bar')).toHaveCount(0);
    });

    test('Compare shows the built-in version beside yours; Restore puts it back', async ({ page }) => {
      await openSettings(page, theme);
      await page.evaluate(
        ([p, t]) => (window as unknown as { __PRISM_PREVIEW_EDIT_PROMPT: (a: string, b: string) => void }).__PRISM_PREVIEW_EDIT_PROMPT(p, t),
        [FRAME, '# Our task\n- Ticket: {{ticket.id}}\n\nBe brief.\n'],
      );
      await editFrame(page);
      await expect(page.getByTestId('prompt-compare')).toHaveCount(0);
      await page.getByTestId('prompt-compare-btn').click();
      const diff = page.getByTestId('prompt-compare');
      await expect(diff).toBeVisible();
      await expect(diff).toHaveAttribute('data-changed', 'true');
      await expect(diff).toContainText('# PRISM task');
      await expect(diff).toContainText('# Our task');
      await expect(diff).toContainText('Be brief.');
      await page.getByTestId('prompt-compare-btn').click();
      await expect(diff).toHaveCount(0);

      await page.getByTestId('prompt-restore-builtin').click();
      await expect(page.getByTestId('prompt-restore-ask')).toBeVisible();
      await page.getByTestId('prompt-restore-ask-confirm').click();
      await expect.poll(() => previewPrompt(page, FRAME)).toBe(BUILT_IN);
      await expect.poll(() => docEditorValue(page, FRAME)).toBe(BUILT_IN);
      await expect(page.getByTestId('prompt-status-slice/frame.md')).toHaveText('Built-in');
      await expect(page.getByTestId('prompt-restore-builtin')).toBeDisabled();
      await page.getByTestId('prompt-compare-btn').click();
      await expect(page.getByTestId('prompt-compare')).toHaveAttribute('data-changed', 'false');
      await expect(page.getByTestId('prompt-compare-same')).toBeVisible();
    });

    test('a role file opens in the same editor from Advanced and is saved with the page', async ({ page }) => {
      await openSettings(page, theme);
      await gotoSection(page, 'advanced');
      await page.getByTestId('settings-agent-spec-implementer.md').click();
      const path = '.prism/agents/implementer.md';
      const editor = page.locator(`[data-testid="doc-editor"][data-path="${path}"]`);
      await expect(editor).toBeVisible();
      await expect(page.getByTestId('settings-agent-spec-editor')).toBeVisible();
      await docEditorFill(page, 'settings-agent-spec-editor', '# Implementer\nSay **hello** to {{role}}.\n');
      await expect(editor.locator('.cm-lp-tag')).toHaveCount(1);
      await expect(page.getByTestId('settings-nav-dot-advanced')).toBeVisible();
      await page.getByTestId('settings-save-all-btn').click();
      await expect.poll(() => previewPrompt(page, path)).toBe('# Implementer\nSay **hello** to {{role}}.\n');
      await expect(page.getByTestId('settings-unsaved-bar')).toHaveCount(0);
    });
  });
}

// ---------------------------------------------------------------------------------------------------------------
// MarkdownField
// ---------------------------------------------------------------------------------------------------------------

/** Type, format with the keyboard and the toolbar, and read the markdown back. */
async function typeAndFormat(page: Page, id: string) {
  const field = page.getByTestId(id);
  await field.click();
  await page.keyboard.type('Plain strong');
  await page.keyboard.press('Shift+Control+ArrowLeft');
  await page.keyboard.press('Control+b');
  await expect.poll(() => fieldValue(page, id)).toBe('Plain **strong**');
  await expect(page.getByTestId(`${id}-tools`)).toBeVisible();
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Item');
  await page.getByTestId(`${id}-tool-bullets`).click();
  await expect.poll(() => fieldValue(page, id)).toBe('- Item');
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Say **hi**');
  await expectFieldValue(page, id, 'Say **hi**');
  // The editor shows it formatted: no asterisks on the line the caret has left, a strong run on the page.
  await page.keyboard.press('Control+Home');
  await expect(field.locator('.cm-lp-strong')).toHaveText('hi');
}

test.describe('MarkdownField in every note box', () => {
  for (const theme of themes) {
    test(`Details: the note for the planner is formatted, queued and rendered; Ctrl+Enter queues (${theme})`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await page.goto('/?preview=cards');
      await useTheme(page, theme);
      await page.getByTestId('kanban-card-T04').click();
      await expect(page.getByTestId('inspector-ticket-id')).toHaveText('T04');
      await typeAndFormat(page, 'inspector-chat-input');
      await page.getByTestId('inspector-chat-submit').click();
      const item = page.getByTestId('inspector-feedback-item').last();
      await expect(item.locator('strong')).toHaveText('hi');
      await expectFieldValue(page, 'inspector-chat-input', '');
      await page.getByTestId('inspector-chat-input').click();
      await page.keyboard.type('Second **note**');
      await page.keyboard.press('Control+Enter');
      await expect(page.getByTestId('inspector-feedback-item')).toHaveCount(2);
      await expect(page.getByTestId('inspector-feedback-item').last().locator('strong')).toHaveText('note');
      await expectFieldValue(page, 'inspector-chat-input', '');
    });
  }

  test('typing before the editor has loaded is kept when it does', async ({ page }) => {
    await page.route(/MarkdownFieldEditor/, async (route) => {
      await new Promise((r) => setTimeout(r, 1200));
      await route.continue();
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=cards');
    await page.getByTestId('kanban-card-T04').click();
    const area = page.locator('textarea[data-testid="inspector-chat-input"]');
    await expect(area).toBeVisible();
    await area.click();
    await page.keyboard.type('typed early ');
    await expect(page.locator('.cm-content[data-testid="inspector-chat-input"]')).toBeVisible({ timeout: 10_000 });
    await page.keyboard.type('and late');
    await expectFieldValue(page, 'inspector-chat-input', 'typed early and late');
    await expect(page.locator('textarea[data-testid="inspector-chat-input"]')).toHaveCount(0);
  });

  test('a note box is 3 lines, grows with its text, and scrolls past 12', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/?preview=cards');
    await page.getByTestId('kanban-card-T04').click();
    const box = page.getByTestId('inspector-chat-input-field').locator('.cm-editor');
    const h0 = (await box.boundingBox())!.height;
    expect(h0).toBeGreaterThanOrEqual(60);
    expect(h0).toBeLessThan(100);
    await page.getByTestId('inspector-chat-input').click();
    for (let i = 0; i < 8; i++) await page.keyboard.type(`line ${i}\n`);
    const h1 = (await box.boundingBox())!.height;
    expect(h1).toBeGreaterThan(h0 + 60);
    for (let i = 0; i < 12; i++) await page.keyboard.type(`more ${i}\n`);
    const h2 = (await box.boundingBox())!.height;
    expect(h2).toBeLessThanOrEqual(260);
    // No line numbers.
    await expect(box.locator('.cm-gutters')).toHaveCount(0);
  });

  test('Kanban: Add a note for the planner takes a formatted note; Ctrl+Enter adds it', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=cards');
    await page.getByTestId('kanban-card-T05').click({ button: 'right' });
    await page.getByTestId('kanban-context-queue-feedback').click();
    await typeAndFormat(page, 'kanban-feedback-input');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByTestId('kanban-feedback-input')).toHaveCount(0);
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-feedback-item').last().locator('strong')).toHaveText('hi');
  });

  test('Plan > Add a note: the dialog field is formatted; Ctrl+Enter sends', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
    await openTab(page, 'plan');
    await page.locator('[data-cmd="add-note"]').click();
    await expect(page.getByTestId('ribbon-note-input')).toBeFocused();
    await typeAndFormat(page, 'ribbon-note-input');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByTestId('ribbon-note-dialog')).toHaveCount(0);
    await expect(page.locator('[data-cmd="send-notes"]')).toContainText(/Send notes \(\d+\)/);
  });

  for (const how of ['the button', 'Ctrl+Enter'] as const) {
    test(`Activity: the note for the agents is formatted; ${how} posts it`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await page.goto('/?preview=phase3');
      await expect(page.getByTestId('facet-shell')).toBeVisible();
      await openTab(page, 'view');
      await openView(page, 'board');
      await expect(page.getByTestId('view-board')).toBeVisible();
      await typeAndFormat(page, 'board-comment-input');
      await expect(page.getByTestId('board-notice')).toHaveCount(0);
      if (how === 'the button') await page.getByTestId('board-comment-send').click();
      else await page.keyboard.press('Control+Enter');
      await expect(page.getByTestId('board-notice')).toBeVisible();
    });
  }

  test('Needs you: the note on a request card is formatted; Ctrl+Enter answers the card', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=needs');
    await expect(page.getByTestId('run-header')).toBeVisible();
    await page.getByTestId('ribbon-bell').click();
    await expect(page.getByTestId('needs-panel')).toBeVisible();
    await typeAndFormat(page, 'run-status-note-T07');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByTestId('run-status-needs-T07')).toHaveCount(0);
    // A gate: Ctrl+Enter approves.
    await page.getByTestId('needs-gate-note-T03').click();
    await page.keyboard.type('Looks **right**');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByTestId('needs-gate-note-T03')).toHaveCount(0);
  });

  test('Details: the gate note and "What did you change?" are fields too', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/?preview=phase4');
    await page.getByTestId('kanban-card-T06').click();
    await expect(page.getByTestId('inspector-gate')).toContainText('Your approval');
    await typeAndFormat(page, 'inspector-gate-note');
    await page.getByTestId('inspector-gate-approve').click();
    await expect(page.getByTestId('inspector-gate-notice')).toContainText('T06 is approved');

    await page.goto('/?preview=cards&human=T08');
    await page.getByTestId('kanban-card-T08').click();
    await expect(page.getByTestId('inspector-human-work')).toBeVisible();
    await typeAndFormat(page, 'inspector-submit-summary');
  });

  test('Add features: describe and constraints are fields; Ctrl+Enter plans', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/?preview=finished&inc=manual');
    await expect(page.getByTestId('run-header')).toBeVisible();
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('add-describe-text')).toBeVisible();
    await typeAndFormat(page, 'add-describe-text');
    await typeAndFormat(page, 'add-describe-constraints');
    await page.getByTestId('add-describe-text').click();
    await page.keyboard.press('Control+Enter');
    await expect(page.getByTestId('plan-progress')).toBeVisible();
  });

  test('New project: the answers are fields; Ctrl+Enter goes to the next step', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Ledger');
    await typeAndFormat(page, 'wizard-q1-user');
    await typeAndFormat(page, 'wizard-q2-workflows');
    await typeAndFormat(page, 'wizard-q3-constraints');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
  });
});
