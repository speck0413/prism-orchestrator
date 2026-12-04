import { expect, test } from '@playwright/test';
import { assertChromeBudget } from './ribbon-nav';
import { gotoSection } from './settings-nav';
import { openSection, passStart } from './wizard-nav';

test.describe('PRISM Slice 6 — Dynamic Model Discovery, Policy, Tier Aliases & Endpoint Probes', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByTestId('facet-shell')).toBeVisible();
  });

  test('round-trips Settings [models] policy & aliases, filters Inspector & Planning Mode selectors, runs Refresh models and endpoint probe, and keeps <= 122 px chrome budget', async ({
    page,
  }) => {
    await assertChromeBudget(page);

    // 1. Trigger "Refresh models" via Ctrl+P Command Palette
    await page.keyboard.press('Control+p');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.getByTestId('command-palette-input').fill('Refresh the model');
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
    await expect(page.getByTestId('settings-section-roles')).toBeVisible();
    await assertChromeBudget(page);

    // Verify default tier aliases (Advanced) & Tailnet endpoint pre-populated (AI tools and models)
    await expect(
      page.getByTestId('settings-endpoint-row-inkling-2-mini'),
    ).toContainText('https://local-llm.example:18753/v1');
    await gotoSection(page, 'advanced');
    await expect(page.getByTestId('settings-section-models')).toBeVisible();
    await expect(page.getByTestId('settings-alias-planning')).toHaveValue(
      'claude-agent/claude-sonnet-5',
    );
    await expect(page.getByTestId('settings-alias-fast')).toHaveValue(
      'inkling-2-mini',
    );
    await expect(page.getByTestId('settings-alias-e2e_vision')).toHaveValue(
      'claude-agent/claude-sonnet-5',
    );
    await gotoSection(page, 'ai');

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
    await gotoSection(page, 'advanced');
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
    await gotoSection(page, 'advanced');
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

    // The Planning row's model picker reflects the filtered effective pool
    await gotoSection(page, 'ai');
    await page.getByTestId('settings-planning-model-select').click();
    await expect(
      page.getByTestId('model-picker-option-claude-sonnet-5-5'),
    ).toBeVisible();
    await expect(
      page.getByTestId('model-picker-option-inkling-2-mini'),
    ).toBeVisible();
    await expect(
      page.getByTestId('model-picker-option-claude-haiku-5-5'),
    ).toHaveCount(0);
    await page.getByTestId('model-picker-option-claude-sonnet-5-5').click();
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
      page.getByTestId('model-picker-option-claude-opus'),
    ).toHaveCount(0);
    await expect(
      page.getByTestId('model-picker-option-claude-opus-5-5'),
    ).toHaveCount(0);

    // Select inkling-2-mini and verify ticket badge updates
    await page.getByRole('option', { name: /inkling-2-mini/ }).click();
    await expect(page.getByTestId('model-badge-T05')).toContainText(
      'inkling-2-mini',
    );

    // 5. Verify Setup Wizard Planning Mode selector is also populated from the filtered effective pool
    await page.keyboard.press('Control+k');
    await expect(page.getByTestId('command-palette-dialog')).toBeVisible();
    await page.getByTestId('command-palette-input').fill('New project');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
    await passStart(page);
    await page.getByTestId('wizard-project-name').fill('Recipe Box');
    await page.getByTestId('wizard-next-btn').click();
    await openSection(page, 'wizard-who-toggle');
    await page.getByTestId('wizard-planning-model-select').click();
    await expect(
      page.getByTestId('model-picker-option-claude-sonnet-5-5'),
    ).toBeVisible();
    await expect(
      page.getByTestId('model-picker-option-inkling-2-mini'),
    ).toBeVisible();
    await expect(
      page.getByTestId('model-picker-option-claude-haiku-5-5'),
    ).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Cancel' }).click();
    await page.getByTestId('wizard-guard-discard').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);

    // Final <= 122 px vertical chrome budget assertion at 1280x800
    await assertChromeBudget(page);
  });
});
