import { expect, test } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { App } from './native';

// A workspace shell keeps its section commands under the "View" tab of the command row.
async function openSection(app: App, id: string): Promise<void> {
{{#if design_kit}}  await app.waitFor('theme-toggle'); // the shell is drawn
  if (!(await app.isDisplayed(`nav-${id}`))) await app.click('tab-view');
{{/if}}  await app.click(`nav-${id}`);
}

// The real app: the built binary with its real backend registry, driven through WebDriver.
// One folder per capability under ui/src/features; each must show up in the app and work.
const ids = readdirSync('ui/src/features', { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

test('the app lists every feature and shows the first one', async () => {
  const app = await App.launch();
  try {
    for (const id of ids) {
      await app.waitFor(`nav-${id}`);
    }
    await app.waitFor(`feature-${ids[0]}`);
  } finally {
    await app.close();
  }
});

for (const id of ids) {
  test(`feature ${id} opens in the app and its real backend answers`, async () => {
    const app = await App.launch();
    try {
      await openSection(app, id);
      expect(await app.text(`feature-${id}`)).not.toBe('');
      await app.waitForText(`status-${id}`, 'backend ready');
    } finally {
      await app.close();
    }
  });
}

{{#if design_kit}}
// The real window at phone width (390 x 844): the bottom bar or the More sheet opens every feature.
test('at phone width every feature opens from the bottom bar or the More sheet', async () => {
  const app = await App.launch();
  try {
    await app.resize(390, 844);
    await app.waitFor(`feature-${ids[0]}`);
    expect(await app.evaluate<number>('innerWidth')).toBeLessThan(600);
    for (const id of ids) {
      if (await app.isDisplayed(`bar-${id}`)) {
        await app.click(`bar-${id}`);
      } else if (await app.isDisplayed('bar-more')) {
        await app.click('bar-more');
        await app.clickCss(`.p-sheet [data-cmd="view.${id}"]`);
      }
      expect(await app.text(`feature-${id}`)).not.toBe('');
      await app.waitForText(`status-${id}`, 'backend ready');
    }
    expect(await app.evaluate<boolean>('document.documentElement.scrollWidth <= innerWidth + 1')).toBe(true);
  } finally {
    await app.close();
  }
});
{{/if}}
