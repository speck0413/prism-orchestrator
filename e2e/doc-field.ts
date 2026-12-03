import { expect, type Page } from '@playwright/test';

// The compact markdown field (MarkdownField) as tests use it. The test id sits on the typing surface: a textarea
// until the editor chunk has loaded, then the editor's text. `fill` works on both; the value is read from the
// field itself, because the editor's text is shown formatted.

/** Replace the text of a field. */
export async function docFill(page: Page, testId: string, text: string): Promise<void> {
  await page.getByTestId(testId).fill(text);
}

/** The text of a field as it will be saved or sent (the markdown, not what is drawn). */
export async function fieldValue(page: Page, testId: string): Promise<string> {
  return page.evaluate((id) => {
    const reg = (window as unknown as { __prismFields?: Record<string, { value: () => string }> }).__prismFields;
    if (reg?.[id]) return reg[id].value();
    const area = document.querySelector<HTMLTextAreaElement>(`textarea[data-testid="${id}"]`);
    return area ? area.value : '';
  }, testId);
}

/** Wait for a field to hold exactly `expected`. */
export async function expectFieldValue(page: Page, testId: string, expected: string | RegExp): Promise<void> {
  if (typeof expected === 'string') await expect.poll(() => fieldValue(page, testId)).toBe(expected);
  else await expect.poll(() => fieldValue(page, testId)).toMatch(expected);
}

/** Replace the text of a document editor embedded in a page (the Prompts and role file editors), by the box's test id. */
export async function docEditorFill(page: Page, boxTestId: string, text: string): Promise<void> {
  await page.getByTestId(boxTestId).locator('.cm-content').fill(text);
}

/** The text of the document editor open on `path`, exactly as it would be saved. */
export async function docEditorValue(page: Page, path: string): Promise<string> {
  return page.evaluate((p) => (window as unknown as { __prismDocs: Record<string, { value: () => string }> }).__prismDocs[p].value(), path);
}

/** What the browser preview has stored for a prompt or role file. */
export async function previewPrompt(page: Page, path: string): Promise<string | undefined> {
  return page.evaluate((p) => (window as unknown as { __PRISM_PREVIEW_READ_PROMPT: (x: string) => string | undefined }).__PRISM_PREVIEW_READ_PROMPT(p), path);
}
