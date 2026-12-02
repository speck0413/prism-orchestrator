import { expect, test, type Page } from '@playwright/test';

async function assertChromeBudget(page: Page) {
  const titleBar = await page.getByTestId('facet-title-bar').boundingBox();
  const viewTabs = await page.getByTestId('facet-view-tabs').boundingBox();
  const commandBar = await page.getByTestId('facet-command-bar').boundingBox();
  const statusBar = await page.getByTestId('facet-status-bar').boundingBox();

  expect(titleBar).not.toBeNull();
  expect(viewTabs).not.toBeNull();
  expect(commandBar).not.toBeNull();
  expect(statusBar).not.toBeNull();

  const totalVerticalChrome =
    titleBar!.height + viewTabs!.height + commandBar!.height + statusBar!.height;
  expect(totalVerticalChrome).toBeLessThanOrEqual(120);
}

test.describe('PRISM Slice 6 — Dynamic Model Discovery, Policy, Tier Aliases & Endpoint Probes', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('round-trips Settings [models] policy & aliases, filters Inspector & Planning Mode selectors, runs Refresh models and endpoint probe, and keeps <= 120px chrome budget', async ({
    page,
  }) => {
    await assertChromeBudget(page);

    // 1. Trigger "Refresh models" via Ctrl+P Command Palette
    await page.keyboard.press('Control+p');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.getByTestId('command-palette-input').fill('Refresh models');
    await expect(page.getByTestId('palette-item-refresh-models')).toBeVisible();
    await page.getByTestId('palette-item-refresh-models').click();
    await expect(page.getByTestId('command-palette-dialog')).toHaveCount(0);

    // Confirm Inspector reflects verified refreshed status & default Tailnet model
    await page.getByTestId('kanban-card-T03').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await expect(page.getByTestId('inspector-models-status')).toContainText('verified');
    await page.getByTestId('inspector-model-override').click();
    await expect(
      page.getByRole('option', { name: /inkling-2-mini/ }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: /claude-sonnet-5-5/ }),
    ).toBeVisible();
    await page.keyboard.press('Escape');
    await page.getByTestId('inspector-close-btn').click();

    // 2. Open Settings -> [models] policy & tier aliases section
    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-section-models')).toBeVisible();
    await assertChromeBudget(page);

    // Verify default tier aliases & Tailnet endpoint pre-populated
    await expect(page.getByTestId('settings-alias-planning')).toHaveValue(
      'claude-agent/claude-sonnet-5',
    );
    await expect(page.getByTestId('settings-alias-fast')).toHaveValue(
      'inkling-2-mini',
    );
    await expect(page.getByTestId('settings-alias-e2e_vision')).toHaveValue(
      'claude-agent/claude-sonnet-5',
    );
    await expect(
      page.getByTestId('settings-endpoint-row-inkling-2-mini'),
    ).toContainText('https://local-llm.example:18753/v1');

    // Run pre-flight Check endpoint probe for inkling-2-mini
    await page.getByTestId('settings-check-endpoint-inkling-2-mini').click();
    await expect(page.getByTestId('settings-endpoint-check-result')).toContainText(
      'inkling-2-mini',
    );
    await expect(page.getByTestId('settings-endpoint-check-result')).toContainText(
      '/v1/models OK',
    );

    // Trigger Refresh models directly in Settings
    await page.getByTestId('settings-refresh-models-btn').click();
    await expect(
      page.getByTestId('settings-models-verification-badge'),
    ).toContainText('Verified');

    // 3. Configure deterministic policy: (discovered ∩ allowed) − denied
    await page
      .getByTestId('settings-models-allowed')
      .fill('claude-sonnet-5-5, inkling-2-mini, claude-haiku-5-5');
    await page.getByTestId('settings-models-denied').fill('claude-haiku-5-5');
    await page.getByTestId('settings-alias-balanced').fill('claude-sonnet-5-5');
    await page.getByTestId('settings-alias-reasoning').fill('claude-sonnet-5-5');

    // Live effective pool preview strictly shows only claude-sonnet-5-5 and inkling-2-mini
    const pool = page.getByTestId('settings-effective-models-pool');
    await expect(
      page.getByTestId('settings-effective-model-claude-sonnet-5-5'),
    ).toBeVisible();
    await expect(
      page.getByTestId('settings-effective-model-inkling-2-mini'),
    ).toBeVisible();
    await expect(
      page.getByTestId('settings-effective-model-claude-haiku-5-5'),
    ).toHaveCount(0);
    await expect(
      page.getByTestId('settings-effective-model-claude-opus'),
    ).toHaveCount(0);
    await expect(pool).toContainText('Effective selectable pool (2)');

    // Save configuration, close Settings, and reopen to verify full round-trip persistence
    await page.getByTestId('settings-save-all-btn').click();
    await expect(page.getByTestId('settings-saved-badge')).toBeVisible();
    await page.getByRole('button', { name: 'Close' }).click();
    await expect(page.getByTestId('settings-dialog')).toHaveCount(0);

    await page.getByTestId('activity-settings-btn').click();
    await expect(page.getByTestId('settings-models-allowed')).toHaveValue(
      'claude-sonnet-5-5, inkling-2-mini, claude-haiku-5-5',
    );
    await expect(page.getByTestId('settings-models-denied')).toHaveValue(
      'claude-haiku-5-5',
    );
    await expect(page.getByTestId('settings-alias-balanced')).toHaveValue(
      'claude-sonnet-5-5',
    );
    await expect(page.getByTestId('settings-alias-reasoning')).toHaveValue(
      'claude-sonnet-5-5',
    );

    // Settings Planning Mode default model dropdown reflects filtered effective pool
    await page.getByTestId('settings-planning-model-select').click();
    await expect(
      page.getByRole('option', { name: 'claude-sonnet-5-5', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: 'inkling-2-mini', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: 'claude-haiku-5-5', exact: true }),
    ).toHaveCount(0);
    await page.getByRole('option', { name: 'claude-sonnet-5-5', exact: true }).click();
    await page.getByTestId('settings-save-all-btn').click();
    await page.getByRole('button', { name: 'Close' }).click();

    // 4. Verify Inspector model dropdown is strictly filtered to the effective pool
    await page.getByTestId('kanban-card-T05').click();
    await expect(page.getByTestId('facet-inspector')).toBeVisible();
    await page.getByTestId('inspector-model-override').click();
    await expect(
      page.getByRole('option', { name: /inkling-2-mini/ }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: /claude-sonnet-5-5/ }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: 'claude-opus', exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole('option', { name: 'claude-opus-5-5', exact: true }),
    ).toHaveCount(0);

    // Select inkling-2-mini and verify ticket badge updates
    await page.getByRole('option', { name: /inkling-2-mini/ }).click();
    await expect(page.getByTestId('model-badge-T05')).toContainText(
      'inkling-2-mini',
    );

    // 5. Verify Setup Wizard Planning Mode selector is also populated from the filtered effective pool
    await page.keyboard.press('Control+k');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.getByTestId('command-palette-input').fill('Setup Wizard');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await page.getByTestId('wizard-planning-model-select').click();
    await expect(
      page.getByRole('option', { name: 'claude-sonnet-5-5', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: 'inkling-2-mini', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('option', { name: 'claude-haiku-5-5', exact: true }),
    ).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Cancel' }).click();

    // Final <= 120px vertical chrome budget assertion at 1280x800
    await assertChromeBudget(page);
  });
});
