import { expect, test, type Page } from '@playwright/test';

// Code files (Monaco): a double-click in the Project panel puts the caret in the file, and unsaved
// edits are guarded like a document's: closing the tab asks, switching tabs keeps them.

async function openLib(page: Page) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await page.getByTestId('side-tab-files').click();
  await page.getByTestId('explorer-file-src/lib.rs').dblclick();
  await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible({ timeout: 20_000 });
}

test('a double-click on a file puts the caret in the editor, not on the row', async ({ page }) => {
  await openLib(page);
  await expect(page.locator('.monaco-editor.focused').first()).toBeVisible();
  await page.keyboard.type('// hello');
  await expect(page.getByTestId('monaco-editor-filepath')).toContainText('●');
});

test('closing a code file with unsaved edits asks; Stay keeps them; switching tabs keeps them', async ({ page }) => {
  await openLib(page);
  await page.keyboard.type('// draft');
  const close = page.getByRole('button', { name: 'Close lib.rs' });
  await close.click();
  const dialog = page.getByTestId('unsaved-dialog');
  await expect(dialog).toContainText('Save your changes to lib.rs?');
  await page.getByTestId('unsaved-stay').click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId('monaco-editor-filepath')).toContainText('●');

  // Another tab shows; the edit is still there when the file comes back.
  await page.getByTestId('file-strip-view').click();
  await expect(page.getByTestId('monaco-code-editor-view')).toBeHidden();
  await page.getByTestId('file-tab-src/lib.rs').click();
  await expect(page.getByTestId('monaco-editor-filepath')).toContainText('●');

  // Save, and the next close asks nothing.
  await page.getByTestId('monaco-save-btn').click();
  await expect(page.getByTestId('monaco-saved-badge')).toBeVisible();
  await expect(page.getByTestId('monaco-editor-filepath')).not.toContainText('●');
  await close.click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId('file-tab-src/lib.rs')).toHaveCount(0);
});

test('Discard closes without saving, and the file is as it was when it opens again', async ({ page }) => {
  await openLib(page);
  await page.keyboard.type('// draft');
  await page.getByRole('button', { name: 'Close lib.rs' }).click();
  await page.getByTestId('unsaved-discard').click();
  await expect(page.getByTestId('file-tab-src/lib.rs')).toHaveCount(0);
  await page.getByTestId('explorer-file-src/lib.rs').dblclick();
  await expect(page.getByTestId('monaco-code-editor-view')).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId('monaco-editor-filepath')).not.toContainText('●');
});
