import { expect, type Locator, type Page } from '@playwright/test';

/** The model picker (ui/src/components/models/ModelPicker.tsx) as the specs drive it. */
export async function openPicker(page: Page, testId: string): Promise<Locator> {
  await page.getByTestId(testId).click();
  const search = page.getByTestId(`${testId}-search`);
  await expect(search).toBeFocused();
  return search;
}

/** Choose a model: its row when the list has it, otherwise typed in as an id. */
export async function chooseModel(page: Page, testId: string, id: string) {
  await openPicker(page, testId);
  const row = page.getByTestId(`model-picker-option-${id}`);
  if ((await row.count()) > 0) {
    await row.click();
  } else {
    await page.getByTestId('model-picker-typed-input').fill(id);
    await page.getByTestId('model-picker-typed-use').click();
  }
  await expect(page.getByTestId(`${testId}-popover`)).toHaveCount(0);
  await expect(page.getByTestId(testId)).toHaveAttribute('data-model', id);
}

/** The ids of the rows an open picker offers, in order (rows for a model that was not found, such
 *  as the one already chosen, are left out: they depend on the place, not on the project). */
export async function optionIds(page: Page): Promise<string[]> {
  return page
    .locator('[role="option"][data-harness]')
    .evaluateAll((els) =>
      els
        .filter((e) => !(e.textContent ?? '').includes('Not found on this computer'))
        .map((e) => (e.getAttribute('data-testid') ?? '').replace('model-picker-option-', '')),
    );
}

/** Look for models again (the browser preview then finds all three Claude models). */
export async function refreshList(page: Page, testId: string) {
  await openPicker(page, testId);
  await page.getByTestId(`${testId}-refresh`).click();
  await expect(page.getByTestId('model-picker-option-claude-opus-5-5')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByTestId(`${testId}-popover`)).toHaveCount(0);
}
