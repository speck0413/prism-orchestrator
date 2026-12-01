import { expect, test } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { App } from './native';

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
      await app.click(`nav-${id}`);
      expect(await app.text(`feature-${id}`)).not.toBe('');
      await app.waitForText(`status-${id}`, 'backend ready');
    } finally {
      await app.close();
    }
  });
}
