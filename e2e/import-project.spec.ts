import { expect, test, type Page } from '@playwright/test';
import { openProjects } from './ribbon-nav';
import { passStart, toReview } from './wizard-nav';

// Importing an existing project (browser preview: `scanImportFolder` and the planner are stood in
// for; the real scan, the plan pipeline and the files written are covered by the Rust tests).
// The flow is the new-project wizard with a "What we found" card in front of the questions.
test.describe('Import an existing project', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
  });

  async function openImport(page: Page) {
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-import-project-btn').click();
    await expect(page.getByTestId('setup-wizard-stepper')).toContainText('What to do next');
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 2 of 5');
  }

  async function lastCreate(page: Page) {
    return page.evaluate(
      () =>
        (window as unknown as { __prismPreviewLastCreate?: Record<string, unknown> })
          .__prismPreviewLastCreate,
    );
  }

  test('reads the folder, shows what it found, asks only the three things, and reaches the review with editable checks', async ({
    page,
  }) => {
    await openImport(page);
    // Nothing to continue with until the folder is read.
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
    await expect(page.getByTestId('wizard-import-found')).toHaveCount(0);
    // The new-project questions are not asked.
    await expect(page.getByTestId('wizard-q1-user')).toHaveCount(0);

    await page.getByTestId('wizard-workspace-root').fill('/work/notes-app');
    await page.getByTestId('wizard-import-scan-btn').click();
    const found = page.getByTestId('wizard-import-found');
    await expect(found).toBeVisible();
    await expect(page.getByTestId('wizard-import-stack')).toContainText('notes-app');
    await expect(page.getByTestId('wizard-import-stack')).toContainText('TypeScript, React, Vite');
    await expect(page.getByTestId('wizard-import-commands')).toContainText('build: npm run build');
    await expect(page.getByTestId('wizard-import-commands')).toContainText('e2e: npm run test:e2e');
    await expect(page.getByTestId('wizard-import-tests')).toContainText(
      '6 end-to-end specs, 0 driving the real app',
    );
    await expect(page.getByTestId('wizard-import-harness-note')).toBeVisible();
    // The name comes from the folder.
    await expect(page.getByTestId('wizard-project-name')).toHaveValue('notes-app');

    // The three questions: what next, what must not break, how to run it.
    await expect(page.getByTestId('wizard-q2-workflows')).toBeVisible();
    await expect(page.getByTestId('wizard-q3-constraints')).toBeVisible();
    await expect(page.getByTestId('wizard-import-run')).toBeVisible();
    await page.getByTestId('wizard-q2-workflows').fill('Tag notes, Filter the list by tag');
    await page.getByTestId('wizard-q3-constraints').fill('Existing notes keep opening in under 2 seconds');

    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-2')).toBeVisible();
    await page.getByTestId('wizard-next-btn').click();
    await expect(page.getByTestId('wizard-step-3')).toBeVisible();
    await expect(page.getByTestId('wizard-import-gates-card')).toHaveCount(0);
    await toReview(page);

    // The first change builds the harness the project lacks; no stack change is offered.
    await expect(page.getByTestId('wizard-stat-tickets')).toHaveText('3');
    await expect(page.getByTestId('wizard-ai-summary')).toContainText('(existing)');
    await expect(page.getByTestId('wizard-stack-change-btn')).toHaveCount(0);
    await page.getByTestId('wizard-slice-toggle-T01').click();
    await expect(page.getByTestId('wizard-step-3')).toContainText(
      'Build an end-to-end test that drives the real app',
    );

    // The detected commands are the checks, and they can be edited.
    const gates = page.getByTestId('wizard-import-gates');
    await expect(gates).toHaveValue('npm run build\nnpm run lint\nnpm test\nnpm run test:e2e');
    await gates.fill('npm run build\nnpm test');
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);

    const created = (await lastCreate(page)) as {
      import: boolean;
      workspace_root: string;
      qa_required_commands: string[];
      dag: { tickets: { title: string }[] };
    };
    expect(created.import).toBe(true);
    expect(created.workspace_root).toBe('/work/notes-app');
    expect(created.qa_required_commands).toEqual(['npm run build', 'npm test']);
    expect(created.dag.tickets[0].title).toBe('Build an end-to-end test that drives the real app');
  });

  test('a folder that is already a PRISM project is refused with a clear message', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/already-prism-app');
    await page.getByTestId('wizard-workspace-root').press('Enter');
    await expect(page.getByTestId('wizard-import-error')).toContainText('already a PRISM project');
    await expect(page.getByTestId('wizard-import-found')).toHaveCount(0);
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
  });

  test('a project with uncommitted changes is refused with the commit-or-stash message', async ({
    page,
  }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/uncommitted-app');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-error')).toContainText(
      "Commit or stash your changes first; PRISM won't touch uncommitted work.",
    );
    await expect(page.getByTestId('wizard-import-found')).toHaveCount(0);
    await expect(page.getByTestId('wizard-next-btn')).toBeDisabled();
  });

  test('a project whose end-to-end specs already drive the real app gets no harness step', async ({
    page,
  }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/real-e2e-app');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-tests')).toContainText('4 driving the real app');
    await expect(page.getByTestId('wizard-import-harness-note')).toHaveCount(0);
    await page.getByTestId('wizard-q2-workflows').fill('Tag notes');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await toReview(page);
    await expect(page.getByTestId('wizard-stat-tickets')).toHaveText('1');
  });

  test('the new-project path is unchanged', async ({ page }) => {
    await page.goto('/');
    await openProjects(page);
    await page.getByTestId('home-new-project-btn').click();
    await expect(page.getByTestId('wizard-step-count')).toHaveText('Step 1 of 5');
    await passStart(page);
    await expect(page.getByTestId('wizard-q1-user')).toBeVisible();
    await expect(page.getByTestId('wizard-import-scan-btn')).toHaveCount(0);
  });

  test('a huge project says exactly what was left out, per folder, and the filter narrows the scan', async ({
    page,
  }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/huge-kernel');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
    await expect(page.getByTestId('wizard-import-scope')).toContainText('Read 30,000 of 30,612 files.');
    const left = page.getByTestId('wizard-import-left-out');
    await expect(left).toContainText('612 files were left out');
    await expect(page.getByTestId('wizard-import-left-out-drivers')).toHaveText('drivers: 480 (past the safety limit)');
    await expect(page.getByTestId('wizard-import-left-out-tools')).toContainText('132');
    await expect(left).toContainText('Only look at these folders');

    // The optional field: changing it clears the old reading, reading again applies it.
    const only = page.getByTestId('wizard-import-paths');
    await only.fill('drivers/net, arch/arm64');
    await expect(page.getByTestId('wizard-import-found')).toHaveCount(0);
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-scope')).toContainText('only in drivers/net, arch/arm64');
    await expect(page.getByTestId('wizard-import-left-out-arch')).toContainText('outside the folders you chose');
    // The choice travels with the project that is created.
    await page.getByTestId('wizard-q2-workflows').fill('Fix the driver');
    await page.getByTestId('wizard-next-btn').click();
    await page.getByTestId('wizard-next-btn').click();
    await toReview(page);
    await page.getByTestId('wizard-create-btn').click();
    await expect(page.getByTestId('setup-wizard-modal')).toHaveCount(0);
    const created = (await lastCreate(page)) as { import: boolean; import_paths: string[] };
    expect(created.import).toBe(true);
    expect(created.import_paths).toEqual(['drivers/net', 'arch/arm64']);
  });

  test('a small project has no left-out warning, and a case collision is called out', async ({ page }) => {
    await openImport(page);
    await page.getByTestId('wizard-workspace-root').fill('/work/notes-app');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-found')).toBeVisible();
    await expect(page.getByTestId('wizard-import-left-out')).toHaveCount(0);
    await expect(page.getByTestId('wizard-import-case-collisions')).toHaveCount(0);
    await page.getByTestId('wizard-workspace-root').fill('/work/collide-repo');
    await page.getByTestId('wizard-import-scan-btn').click();
    await expect(page.getByTestId('wizard-import-case-collisions')).toContainText('include/Foo.h  and  include/foo.h');
  });
});
