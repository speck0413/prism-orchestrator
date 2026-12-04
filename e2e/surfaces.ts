import { expect, type Page } from '@playwright/test';
import { openProjects, openTab, openView } from './ribbon-nav';
import { gotoSection, type SettingsSectionId } from './settings-nav';
import { next, passStart, toPlanning, toReview, toSetup } from './wizard-nav';

// Every main view, panel, dialog, wizard step and Settings section, each reached from a fresh page
// load. The wording and accessibility specs walk this list, so a surface added here is checked by
// both. A surface opens in the browser preview; nothing here needs the desktop app.

export type Theme = 'light' | 'dark';

export interface Surface {
  name: string;
  query?: string;
  /** The preview's document gallery has no shell around it. */
  gallery?: boolean;
  /** Open the surface on a freshly loaded page. */
  open: (page: Page) => Promise<void>;
}

export async function setTheme(page: Page, mode: Theme) {
  const shell = page.getByTestId('facet-shell');
  for (let i = 0; i < 3 && (await shell.getAttribute('data-theme-mode')) !== mode; i += 1) {
    await page.getByTestId('theme-toggle-btn').click();
  }
  await expect(shell).toHaveAttribute('data-theme-mode', mode);
}

/** Load a surface's page, set the theme, open the surface. */
export async function enter(page: Page, surface: Surface, theme: Theme) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`/${surface.query ? `?${surface.query}` : ''}`);
  if (surface.gallery) {
    await page.goto(`/?${surface.query}&theme=${theme}`);
    await expect(page.getByTestId('gallery')).toBeVisible();
    return;
  }
  await expect(page.getByTestId('facet-shell')).toBeVisible();
  await setTheme(page, theme);
  await surface.open(page);
}

const none = async () => {};

async function openWizard(page: Page) {
  await openProjects(page);
  await page.getByTestId('home-new-project-btn').click();
  await expect(page.getByTestId('setup-wizard-modal')).toBeVisible();
}

async function fillDescribe(page: Page) {
  await page.getByTestId('wizard-project-name').fill('Recipe Box');
  await page.getByTestId('wizard-q1-user').fill('Home cooks');
  await page.getByTestId('wizard-q2-workflows').fill('Save a recipe, search recipes');
}

async function openSettingsSection(page: Page, id: SettingsSectionId) {
  await page.getByTestId('activity-settings-btn').click();
  await expect(page.getByTestId('settings-view')).toBeVisible();
  await gotoSection(page, id);
}

const SETTINGS: { id: SettingsSectionId; label: string }[] = [
  { id: 'ai', label: 'AI tools and models' },
  { id: 'spending', label: 'Spending' },
  { id: 'permissions', label: 'What agents may run' },
  { id: 'flow', label: 'How work flows' },
  { id: 'prompts', label: 'Prompts' },
  { id: 'window', label: 'Window' },
  { id: 'advanced', label: 'Advanced' },
];

export const SURFACES: Surface[] = [
  { name: 'Board', open: async (p) => expect(p.getByTestId('kanban-columns')).toBeVisible() },
  {
    name: 'Board with every card state',
    query: 'preview=cards',
    open: async (p) => expect(p.getByTestId('kanban-card-T04')).toBeVisible(),
  },
  {
    name: 'Activity',
    open: async (p) => {
      await openView(p, 'board');
      await expect(p.getByTestId('board-count')).toBeVisible();
    },
  },
  {
    name: 'Timeline',
    open: async (p) => {
      await openView(p, 'gantt');
      await expect(p.getByTestId('gantt-connectors-svg')).toBeAttached();
    },
  },
  {
    name: 'Coverage',
    open: async (p) => {
      await openView(p, 'matrix');
      await expect(p.getByTestId('vertical-slices-table')).toBeVisible();
    },
  },
  {
    name: 'Specification',
    open: async (p) => {
      await openView(p, 'prd');
      await expect(p.getByTestId('view-prd')).toBeVisible();
    },
  },
  {
    name: 'Details panel',
    query: 'preview=cards',
    open: async (p) => {
      await p.getByTestId('kanban-card-T04').click();
      await expect(p.getByTestId('facet-inspector')).toBeVisible();
    },
  },
  {
    name: 'Card menu',
    query: 'preview=cards',
    open: async (p) => {
      await p.getByTestId('kanban-card-menu-T04').click();
      await expect(p.getByTestId('card-menu')).toBeVisible();
    },
  },
  {
    name: 'Needs you panel',
    query: 'preview=needs',
    open: async (p) => {
      await p.getByTestId('run-primary').getByRole('button').click();
      await expect(p.getByTestId('needs-panel')).toBeVisible();
    },
  },
  {
    name: 'Needs you panel with an add-on card and a brief',
    query: 'preview=packs',
    open: async (p) => {
      await p.getByTestId('run-primary').getByRole('button').click();
      await expect(p.getByTestId('pack-approve-sv')).toBeVisible();
      await expect(p.getByTestId('gate-brief-T03')).toBeVisible();
    },
  },
  {
    name: 'Details panel with required evidence',
    query: 'preview=packs',
    open: async (p) => {
      await p.getByTestId('kanban-card-T03').click();
      await expect(p.getByTestId('inspector-evidence-section')).toBeVisible();
    },
  },
  {
    name: 'Settings, Add-ons list',
    query: 'preview=packs',
    open: async (p) => {
      await openSettingsSection(p, 'ai');
      await expect(p.getByTestId('addons-list')).toBeVisible();
    },
  },
  {
    name: 'Spending cap reached',
    query: 'preview=spendcap',
    open: async (p) => expect(p.getByTestId('run-header')).toBeVisible(),
  },
  { name: 'Run header, not started', query: 'preview=notstarted', open: async (p) => expect(p.getByTestId('run-header')).toBeVisible() },
  { name: 'Run header, building', query: 'preview=building', open: async (p) => expect(p.getByTestId('run-header')).toBeVisible() },
  { name: 'Run header, waiting for usage', query: 'preview=usage', open: async (p) => expect(p.getByTestId('run-header')).toBeVisible() },
  { name: 'Run header, finished', query: 'preview=finished', open: async (p) => expect(p.getByTestId('run-header')).toBeVisible() },
  {
    name: 'Stop now dialog',
    query: 'preview=building',
    open: async (p) => {
      await p.getByTestId('run-more').click();
      await p.getByRole('menuitem', { name: /Stop now/ }).click();
      await expect(p.getByTestId('run-stop-dialog')).toBeVisible();
    },
  },
  {
    name: 'Empty board',
    query: 'preview=noplan',
    open: async (p) => expect(p.getByTestId('facet-shell')).toBeVisible(),
  },
  {
    name: 'Command palette',
    open: async (p) => {
      await p.keyboard.press('Control+k');
      await expect(p.getByTestId('command-palette-dialog')).toBeVisible();
    },
  },
  {
    name: 'Command palette with a search',
    open: async (p) => {
      await p.keyboard.press('Control+k');
      await p.getByTestId('command-palette-input').fill('T0');
      await expect(p.getByTestId('command-palette-dialog')).toBeVisible();
    },
  },
  {
    name: 'Add a note dialog',
    open: async (p) => {
      await openTab(p, 'plan');
      await p.locator('[data-cmd="add-note"]').click();
      await expect(p.getByTestId('ribbon-note-dialog')).toBeVisible();
    },
  },
  {
    name: 'Project panel',
    open: async (p) => expect(p.getByTestId('facet-side-panel')).toBeVisible(),
  },
  {
    name: 'Changes and logs, Changes',
    open: async (p) => {
      await p.getByTestId('status-engineering-drawer-toggle').click();
      await expect(p.getByTestId('drawer-panel-git')).toBeVisible();
    },
  },
  {
    name: 'Changes and logs, Logs and checks',
    open: async (p) => {
      await p.getByTestId('status-engineering-drawer-toggle').click();
      await p.getByTestId('drawer-tab-audit').click();
      await expect(p.getByTestId('drawer-panel-audit')).toBeVisible();
    },
  },
  {
    name: 'Usage and cost dialog',
    open: async (p) => {
      await p.getByTestId('status-usage-summary').click();
      await expect(p.getByTestId('usage-panel')).toBeVisible();
    },
  },
  {
    name: 'Your projects',
    open: async (p) => {
      await openProjects(p);
      await expect(p.getByTestId('home-hub-view')).toBeVisible();
    },
  },
  {
    name: 'Your projects, a missing folder',
    query: 'preview=recents',
    open: async (p) => {
      await openProjects(p);
      await expect(p.getByTestId('home-project-error-deleted-notes')).toBeVisible();
    },
  },
  {
    name: 'Your projects, nothing yet',
    query: 'preview=noprojects',
    open: async (p) => {
      await openProjects(p);
      await expect(p.getByTestId('home-hub-view')).toBeVisible();
    },
  },
  {
    name: 'Project card menu',
    open: async (p) => {
      await openProjects(p);
      await p.getByTestId('home-card-menu-prism-telemetry-cli').click();
      await expect(p.getByTestId('home-card-menu-open')).toBeVisible();
    },
  },
  {
    name: 'Wizard, Start',
    open: async (p) => {
      await openWizard(p);
      await expect(p.getByTestId('wizard-start-cards')).toBeVisible();
    },
  },
  {
    name: 'Wizard, Describe it',
    open: async (p) => {
      await openWizard(p);
      await passStart(p);
    },
  },
  {
    name: "Wizard, How it's built",
    open: async (p) => {
      await openWizard(p);
      await passStart(p);
      await fillDescribe(p);
      await toSetup(p);
    },
  },
  {
    name: 'Wizard, Planning',
    query: 'plan=manual',
    open: async (p) => {
      await openWizard(p);
      await passStart(p);
      await fillDescribe(p);
      await toSetup(p);
      await next(p);
      await expect(p.getByTestId('wizard-planning-heading').or(p.getByTestId('wizard-plan-failed'))).toBeVisible();
    },
  },
  {
    name: 'Wizard, Planning failed',
    query: 'plan=fail',
    open: async (p) => {
      await openWizard(p);
      await passStart(p);
      await fillDescribe(p);
      await toSetup(p);
      await next(p);
      await expect(p.getByTestId('wizard-plan-failed')).toBeVisible();
    },
  },
  {
    name: 'Wizard, Review the plan',
    open: async (p) => {
      await openWizard(p);
      await passStart(p);
      await fillDescribe(p);
      await toSetup(p);
      await toPlanning(p);
      await toReview(p);
    },
  },
  {
    name: 'Wizard, Bring in a folder',
    open: async (p) => {
      await openProjects(p);
      await p.getByTestId('home-import-project-btn').click();
      await expect(p.getByTestId('wizard-workspace-root')).toBeVisible();
    },
  },
  {
    name: 'Wizard, Bring in a folder, what was found',
    open: async (p) => {
      await openProjects(p);
      await p.getByTestId('home-import-project-btn').click();
      await p.getByTestId('wizard-workspace-root').fill('/work/notes-app');
      await p.getByTestId('wizard-import-scan-btn').click();
      await expect(p.getByTestId('wizard-import-found')).toBeVisible();
    },
  },
  {
    name: 'Wizard, Bring in a very large repository',
    open: async (p) => {
      await openProjects(p);
      await p.getByTestId('home-import-project-btn').click();
      await p.getByTestId('wizard-workspace-root').fill('/work/huge-kernel');
      await p.getByTestId('wizard-import-scan-btn').click();
      await expect(p.getByTestId('wizard-import-scope-gate')).toBeVisible();
    },
  },
  {
    name: 'Wizard, Start from GitHub',
    open: async (p) => {
      await openTab(p, 'home');
      await p.locator('[data-cmd="start-from-github"]').click();
      await expect(p.getByTestId('github-start-panel')).toBeVisible();
    },
  },
  {
    name: 'Add features, Describe',
    query: 'preview=finished&inc=manual',
    open: async (p) => {
      await p.getByTestId('run-primary').getByRole('button').click();
      await expect(p.getByTestId('add-wizard')).toBeVisible();
    },
  },
  {
    name: 'Add features, Planning',
    query: 'preview=finished&inc=manual',
    open: async (p) => {
      await p.getByTestId('run-primary').getByRole('button').click();
      await p.getByTestId('add-describe-text').fill('Let people sign a PDF.');
      await p.getByTestId('add-plan-btn').click();
      await expect(p.getByTestId('plan-progress')).toBeVisible();
    },
  },
  {
    name: 'Add features, Review',
    query: 'preview=finished&inc=manual',
    open: async (p) => {
      await p.getByTestId('run-primary').getByRole('button').click();
      await p.getByTestId('add-describe-text').fill('Let people sign a PDF.');
      await p.getByTestId('add-plan-btn').click();
      await expect(p.getByTestId('plan-progress')).toBeVisible();
      await p.evaluate(() => {
        (window as unknown as { __PRISM_PREVIEW_INCREMENT: { finish: () => void } }).__PRISM_PREVIEW_INCREMENT.finish();
      });
      await p.getByTestId('add-review-btn').click();
      await expect(p.getByTestId('add-review-stats')).toBeVisible();
    },
  },
  {
    name: 'Board with scopes',
    query: 'preview=scopes',
    open: async (p) => expect(p.getByTestId('scope-strip')).toBeVisible(),
  },
  {
    name: 'Scope menu',
    query: 'preview=scopes',
    open: async (p) => {
      await p.getByTestId('scope-switcher').click();
      await expect(p.getByTestId('scope-menu')).toBeVisible();
    },
  },
  {
    name: 'Scope picker',
    query: 'preview=scopes',
    open: async (p) => {
      await p.getByTestId('scope-strip-new').click();
      await p.getByTestId('scope-expand-drivers').click();
      await p.getByTestId('scope-change-drivers/gpu').check();
      await p.getByTestId('scope-name').fill('Graphics');
      await expect(p.getByTestId('scope-chip-change-drivers/gpu')).toBeVisible();
    },
  },
  {
    name: 'Scope picker, Describe it',
    query: 'preview=scopes',
    open: async (p) => {
      await p.getByTestId('scope-strip-new').click();
      await p.getByTestId('scope-view-describe').click();
      await p.getByTestId('scope-describe-text').fill('The USB serial drivers');
      await p.getByTestId('scope-describe-find').click();
      await expect(p.getByTestId('scope-found')).toBeVisible();
    },
  },
  {
    name: 'Add features, Describe in a scope',
    query: 'preview=scopes&inc=manual',
    open: async (p) => {
      await openTab(p, 'home');
      await p.locator('[data-cmd="add-features"]').click();
      await expect(p.getByTestId('add-scope')).toBeVisible();
    },
  },
  {
    name: 'Stand-up review dialog',
    open: async (p) => {
      await openView(p, 'gantt');
      await p.getByTestId('gantt-watch-review-m1-core-viewer').click();
      await expect(p.getByTestId('standup-review-dialog')).toBeVisible();
    },
  },
  {
    name: 'Document editor',
    query: 'preview=documents&fixture=all',
    open: none,
    gallery: true,
  },
  ...SETTINGS.map<Surface>(({ id, label }) => ({
    name: `Settings, ${label}`,
    open: (p) => openSettingsSection(p, id),
  })),
];
