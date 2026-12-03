import { expect, test, type Page } from '@playwright/test';
import { openTab } from './ribbon-nav';

// The run header: one band under the ribbon, one headline from one function. These tests use the
// browser preview's scenarios (`?preview=...`), one per state of the header.

const SHOTS = process.env.PRISM_SHOTS_DIR;

async function open(page: Page, scenario?: string) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(scenario ? `/?preview=${scenario}` : '/');
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await expect(page.getByTestId('run-header')).toBeVisible();
}

async function shot(page: Page, name: string) {
  if (!SHOTS) return;
  await page.screenshot({ path: `${SHOTS}/${name}.png`, clip: { x: 0, y: 0, width: 1280, height: 330 } });
}

interface Case {
  scenario: string;
  state: string;
  word: string;
  primary: string | RegExp;
  progress: string;
  now?: string | RegExp;
}

const CASES: Case[] = [
  { scenario: 'notstarted', state: 'notstarted', word: 'Not started', primary: 'Start building', progress: '2 of 7', now: /Press Start building/ },
  { scenario: 'starting', state: 'starting', word: 'Starting', primary: 'Starting…', progress: '2 of 7', now: /Checking the project and tools/ },
  { scenario: 'building', state: 'building', word: 'Building', primary: 'Pause', progress: '2 of 7', now: /T03 running checks · 3 min/ },
  { scenario: 'pausing', state: 'pausing', word: 'Pausing', primary: 'Pausing…', progress: '2 of 7', now: /T04 writing code/ },
  { scenario: 'permission', state: 'needs', word: 'Waiting for you', primary: 'Review 1 request', progress: '2 of 7', now: /T05 .*cargo test --quiet/ },
  { scenario: 'usage', state: 'usage', word: 'Waiting for usage', primary: 'Pause', progress: '2 of 7', now: /picks up again by itself at/ },
  { scenario: 'paused', state: 'paused', word: 'Paused', primary: 'Resume', progress: '2 of 7', now: /T03 running checks · T04 writing code/ },
  { scenario: 'finished', state: 'finished', word: 'Finished', primary: 'Add features', progress: '7 of 7', now: /All 7 tickets are done/ },
];

test.describe('Run header states', () => {
  for (const c of CASES) {
    test(`${c.state}: word, state, one primary button and one headline (${c.scenario})`, async ({ page }) => {
      await open(page, c.scenario);
      const header = page.getByTestId('run-header');
      await expect(page.getByTestId('run-state-word')).toHaveText(c.word);
      await expect(page.getByTestId('run-state-word')).toHaveAttribute('data-state', c.state);
      await expect(header).toHaveAttribute('data-state', c.state);
      await expect(page.getByTestId('run-primary')).toHaveText(c.primary);
      await expect(page.getByTestId('run-primary').getByRole('button')).toHaveCount(1);

      // Exactly one headline: the old banner headline and the old status line are gone.
      await expect(page.getByTestId('run-state-word')).toHaveCount(1);
      await expect(page.getByTestId('run-status-headline')).toHaveCount(0);
      await expect(page.getByTestId('run-control-status')).toHaveCount(0);
      await expect(page.getByTestId('run-controls')).toHaveCount(0);

      // Progress counts tickets, as a determinate bar with the same words.
      const bar = page.getByTestId('run-progress');
      await expect(page.getByTestId('run-progress-text')).toContainText(`${c.progress} tickets done`);
      await expect(bar).toHaveAttribute('role', 'progressbar');
      await expect(bar).toHaveAttribute('aria-label', `${c.progress} tickets done`);
      await expect(bar).toHaveAttribute('aria-valuemax', '7');
      if (c.now) await expect(page.getByTestId('run-now')).toContainText(c.now);

      // Nobody sees the word "blocked" in the header.
      await expect(header).not.toContainText(/blocked/i);
      await expect(page.getByTestId('run-cost')).toBeVisible();
    });
  }

  test('the starting state shows a busy, disabled primary button', async ({ page }) => {
    await open(page, 'starting');
    const button = page.getByTestId('run-primary').getByRole('button');
    await expect(button).toBeDisabled();
    await expect(button).toHaveAttribute('data-busy', 'true');
  });

  test('building: the cost button shows spend and cap and opens usage and cost', async ({ page }) => {
    await open(page, 'building');
    const cost = page.getByTestId('run-cost');
    await expect(cost).toContainText('Spent so far');
    await expect(cost).toContainText('$4.82');
    await expect(cost).toContainText('cap $15.00');
    await cost.click();
    await expect(page.getByTestId('usage-panel')).toBeVisible();
  });

  test('needs you: the header takes the needs-you tint and Review opens the request details', async ({ page }) => {
    await open(page, 'permission');
    await expect(page.getByTestId('run-state-sub')).toHaveText('1 thing needs your answer');
    await expect(page.getByTestId('run-status-details')).toHaveCount(0);
    await page.getByTestId('run-primary').getByRole('button').click();
    await expect(page.getByTestId('run-status-details')).toBeVisible();
    await expect(page.getByTestId('run-status-allow-T05')).toContainText('cargo test --quiet');
  });

  test('the primary button is busy from click until the run changes state', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_DELAY_MS: number }).__PRISM_PREVIEW_DELAY_MS = 700;
    });
    await open(page, 'building');
    const button = page.getByTestId('run-primary').getByRole('button');
    await button.click();
    await expect(button).toHaveAttribute('data-busy', 'true');
    await expect(button).toBeDisabled();
    await expect(page.getByTestId('run-state-word')).toHaveText('Paused');
    await expect(page.getByTestId('run-primary')).toHaveText('Resume');
    await expect(page.getByTestId('run-primary').getByRole('button')).not.toHaveAttribute('data-busy', 'true');
  });

  test('Pause then Resume through the primary button keeps the old test ids', async ({ page }) => {
    await open(page, 'building');
    await expect(page.getByTestId('exec-pause-btn')).toBeVisible();
    await page.getByTestId('run-control-pause').click();
    await expect(page.getByTestId('run-state-word')).toHaveText('Paused');
    await expect(page.getByTestId('exec-resume-btn')).toBeVisible();
    await page.getByTestId('run-control-resume').click();
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
  });

  test('usage: the secondary button goes to the model settings', async ({ page }) => {
    await open(page, 'usage');
    await page.getByTestId('run-secondary').click();
    await expect(page.getByTestId('run-header')).toHaveCount(0);
    await expect(page.getByTestId('settings-view')).toBeVisible();
  });

  test('acceptance adds today\'s line in plain words', async ({ page }) => {
    await open(page, 'acceptance');
    const line = page.getByTestId('run-acceptance');
    await expect(line).toHaveText('Final try-out, round 2 · 70% works · 3 serious problems');
  });
});

test.describe('Stop now', () => {
  test('asks first, explains what happens to the steps, and stops only when confirmed', async ({ page }) => {
    await open(page, 'building');
    await page.getByTestId('run-more').click();
    await page.getByTestId('run-control-stop').click();
    const dialog = page.getByTestId('run-stop-dialog');
    await expect(dialog).toContainText('redone when you resume');
    await expect(dialog).toContainText('T03 running checks');
    await expect(page.getByRole('alertdialog').or(page.getByRole('dialog'))).toContainText('Stop the build now?');
    await page.getByTestId('run-stop-cancel').click();
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');

    await page.getByTestId('run-more').click();
    await page.getByTestId('run-control-stop').click();
    await page.getByTestId('run-stop-confirm').click();
    await expect(page.getByTestId('run-state-word')).toHaveText('Paused');
    await expect(page.getByTestId('run-state-sub')).toHaveText('Stopped by you');
    await expect(page.getByTestId('run-primary')).toHaveText('Resume');
  });

  test('is disabled while nothing is running, and the menu has its five actions', async ({ page }) => {
    await open(page, 'notstarted');
    await page.getByTestId('run-more').click();
    await expect(page.getByRole('menuitem')).toHaveText([
      'Pause after the current steps',
      'Stop now…',
      'Usage and cost',
      'Spending cap…',
      'Add features…',
    ]);
    await expect(page.getByTestId('run-control-stop')).toHaveAttribute('aria-disabled', 'true');
    await page.getByTestId('run-menu-cap').click();
    await expect(page.getByTestId('settings-view')).toBeVisible();
  });

  test('the command palette command opens the same dialog', async ({ page }) => {
    await open(page, 'building');
    await page.keyboard.press('Control+k');
    await page.getByTestId('command-palette-input').fill('Stop the build');
    await page.getByTestId('palette-item-run-stop').click();
    await expect(page.getByTestId('run-stop-dialog')).toBeVisible();
  });
});

test.describe('Window title and request badge', () => {
  test('the title gets "(n) Needs you —" only while something needs you', async ({ page }) => {
    await open(page, 'permission');
    await expect(page).toHaveTitle(/^\(1\) Needs you — .*PRISM$/);
    await open(page, 'building');
    await expect(page).toHaveTitle(/^[^(].*PRISM$/);
    await expect(page).not.toHaveTitle(/Needs you/);
  });

  test('the bell count and the title stay correct while Settings or Projects is open', async ({ page }) => {
    await open(page, 'permission');
    const bell = page.getByTestId('ribbon-bell');
    await expect(bell).toHaveAttribute('aria-label', 'Requests that need you: 1');

    await openTab(page, 'settings');
    await expect(page.getByTestId('settings-view')).toBeVisible();
    // The header and details are not on screen in Settings, the count still is.
    await expect(page.getByTestId('run-header')).toHaveCount(0);
    await expect(bell).toHaveAttribute('aria-label', 'Requests that need you: 1');
    await expect(page).toHaveTitle(/^\(1\) Needs you — /);

    // Answering from the details (Allow) lowers the count everywhere, even after Settings was open.
    await bell.click();
    await expect(page.getByTestId('run-header')).toBeVisible();
    await expect(page.getByTestId('run-status-details')).toBeVisible();
    await page.getByTestId('run-status-allow-T05').click();
    await expect(page.getByTestId('run-state-word')).not.toHaveText('Waiting for you');
    await expect(bell).toHaveAttribute('aria-label', 'Requests that need you');
    await expect(page).not.toHaveTitle(/Needs you/);

    await openTab(page, 'settings');
    await expect(bell).toHaveAttribute('aria-label', 'Requests that need you');
  });

  test('a request that arrives while Settings is open is counted', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_POLL_MS: number }).__PRISM_PREVIEW_POLL_MS = 200;
    });
    await open(page, 'building');
    const bell = page.getByTestId('ribbon-bell');
    await expect(bell).toHaveAttribute('aria-label', 'Requests that need you');
    await openTab(page, 'settings');
    await expect(page.getByTestId('settings-view')).toBeVisible();
    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_ADD_REQUEST?: () => void }).__PRISM_PREVIEW_ADD_REQUEST?.();
    });
    await expect(bell).toHaveAttribute('aria-label', 'Requests that need you: 1');
    await expect(page).toHaveTitle(/^\(1\) Needs you — /);
  });
});

test.describe('Lost contact', () => {
  test('three failed polls in a row show Lost contact; Try again recovers', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_POLL_MS: number }).__PRISM_PREVIEW_POLL_MS = 150;
    });
    await open(page, 'building');
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');

    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_READS_FAIL: boolean }).__PRISM_PREVIEW_READS_FAIL = true;
    });
    await expect(page.getByTestId('run-state-word')).toHaveText('Lost contact');
    await expect(page.getByTestId('run-state-sub')).toHaveText('PRISM cannot read the project folder');
    await expect(page.getByTestId('run-primary')).toHaveText('Try again');
    await expect(page.getByTestId('run-now')).toContainText('T03 running checks');
    await shot(page, 'dark-lost');

    await page.evaluate(() => {
      (window as unknown as { __PRISM_PREVIEW_READS_FAIL: boolean }).__PRISM_PREVIEW_READS_FAIL = false;
    });
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
  });

  test('one good poll resets the count', async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __PRISM_PREVIEW_POLL_MS: number }).__PRISM_PREVIEW_POLL_MS = 150;
    });
    await open(page, 'building');
    await page.evaluate(() => {
      const w = window as unknown as { __PRISM_PREVIEW_READS_FAIL: boolean };
      w.__PRISM_PREVIEW_READS_FAIL = true;
      setTimeout(() => {
        w.__PRISM_PREVIEW_READS_FAIL = false;
      }, 200);
    });
    await page.waitForTimeout(900);
    await expect(page.getByTestId('run-state-word')).toHaveText('Building');
  });
});

test.describe('Contrast', () => {
  function channels(rgb: string): [number, number, number] {
    const m = rgb.match(/rgba?\((\d+), (\d+), (\d+)/);
    return [Number(m![1]), Number(m![2]), Number(m![3])];
  }
  function luminance([r, g, b]: [number, number, number]): number {
    const f = (v: number) => {
      const s = v / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  }
  function ratio(a: string, b: string): number {
    const la = luminance(channels(a));
    const lb = luminance(channels(b));
    return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
  }

  for (const mode of ['light', 'dark'] as const) {
    for (const scenario of ['notstarted', 'starting', 'building', 'pausing', 'permission', 'usage', 'paused', 'finished']) {
      test(`${mode}: state word and sub line are readable on the ${scenario} header`, async ({ page }) => {
        await open(page, scenario);
        if (mode === 'light') await page.getByTestId('theme-toggle-btn').click();
        await expect(page.getByTestId('facet-shell')).toHaveAttribute('data-theme-mode', mode);
        const read = (id: string) =>
          page.getByTestId(id).evaluate((el) => getComputedStyle(el).color);
        const bg = await page.getByTestId('run-header').evaluate((el) => getComputedStyle(el).backgroundColor);
        expect(ratio(await read('run-state-word'), bg)).toBeGreaterThanOrEqual(4.5);
        expect(ratio(await read('run-state-sub'), bg)).toBeGreaterThanOrEqual(4.5);
        await shot(page, `${mode}-${scenario}`);
      });
    }
  }
});
