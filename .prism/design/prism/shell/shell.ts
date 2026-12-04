// The starter shell (UI-20 to UI-32), built from the command registry and the features.
//
//   simple     one job, up to 5 sections: sections as tabs in the app bar; no command row.
//   data       collections of records: the same frame (a feature draws its own filter row and table).
//   workspace  a document or project: tabs name command groups, a command row (the ribbon) shows the
//              selected tab's commands, and Ctrl+K opens the command palette.
//
// Wide windows get the app bar (and the ribbon). Below 600 px the app bar holds the title and the
// theme button, and a 56 px bottom bar takes over: the sections (simple, data) or up to four commands
// marked `phone: 'bar'` (workspace), then "More", whose sheet lists every command. See
// shell-demo.html and the guide. Features never edit this file; they add `commands` and `icon`.
import { getThemeMode, setThemeMode, type ThemeMode } from '../theme/tokens';
import {
  collectCommands,
  matchShortcut,
  runCommand,
  type Command,
  type CommandContext,
  type ShellFeature,
} from './commands';
import { icon } from './icons';
import { createSheet } from './sheet';
import { emptyState } from './states';

export type ShellKind = 'simple' | 'workspace' | 'data';

export interface ShellOptions {
  appName: string;
  shell: ShellKind;
}

/** The sections of a simple or data shell the bottom bar shows before it adds "More". */
const BAR_MAX = 5;
/** Commands of a workspace bottom bar, besides "More". */
const BAR_COMMANDS = 4;

function make<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className = '',
  attrs: Record<string, string> = {},
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (className) el.className = className;
  for (const [name, value] of Object.entries(attrs)) el.setAttribute(name, value);
  return el;
}

const slug = (text: string) => text.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

/** Left and Right move between the buttons of a toolbar or tab list. */
function arrowKeys(container: HTMLElement, selector: string): void {
  container.addEventListener('keydown', (event) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    const all = [...container.querySelectorAll<HTMLElement>(selector)];
    const at = all.indexOf(document.activeElement as HTMLElement);
    if (at < 0 || all.length < 2) return;
    const next = (at + (event.key === 'ArrowRight' ? 1 : all.length - 1)) % all.length;
    all[next].focus();
    event.preventDefault();
  });
}

export function mountShell(root: HTMLElement, features: ShellFeature[], options: ShellOptions): void {
  const workspace = options.shell === 'workspace';
  const commands: Command[] = collectCommands(features);
  let current = '';
  let unmountFeature: void | (() => void);
  let selectedTab = '';

  const ctx: CommandContext = {
    get feature() {
      return current;
    },
    show,
  };
  const sheet = createSheet(() => commands, ctx);

  const app = make('div', 'p-app', { 'data-shell': options.shell });
  const bar = make('header', 'p-appbar');
  const mark = make('span');
  mark.style.display = 'flex';
  mark.append(icon('app', 'p-icon'));
  const title = make('h1', 'p-appbar-title');
  title.textContent = options.appName;
  const tabs = make('div', 'p-tabs', { role: 'tablist', 'aria-label': workspace ? 'Command groups' : 'Sections' });
  bar.append(mark, title, tabs);

  if (workspace) {
    const palette = make('button', 'p-btn p-btn-quiet p-wide-only', { 'data-testid': 'palette-open' });
    palette.type = 'button';
    palette.append(icon('search'), Object.assign(make('span'), { textContent: 'Search commands (Ctrl+K)' }));
    palette.addEventListener('click', () => sheet.open());
    bar.append(palette);
  }

  const themeButton = make('button', 'p-btn p-btn-quiet p-btn-icon', { 'data-testid': 'theme-toggle' });
  themeButton.type = 'button';
  themeButton.append(icon('theme'));
  const NEXT: Record<ThemeMode, ThemeMode> = { light: 'dark', dark: 'system', system: 'light' };
  const labelTheme = () => {
    const text = `Theme: ${getThemeMode()}. Switch theme`;
    themeButton.setAttribute('aria-label', text);
    themeButton.title = text;
  };
  themeButton.addEventListener('click', () => {
    setThemeMode(NEXT[getThemeMode()]);
    labelTheme();
  });
  labelTheme();
  bar.append(themeButton);
  app.append(bar);

  // Tabs: the sections (simple, data) or the command groups (workspace).
  const tabNames = [...new Set(commands.map((c) => c.tab))];
  const view = make('main', 'p-main', { id: 'view' });

  function drawTabs(): void {
    tabs.replaceChildren();
    if (workspace) {
      for (const name of tabNames) {
        const tab = make('button', 'p-tab', {
          role: 'tab',
          'data-testid': `tab-${slug(name)}`,
          'aria-selected': String(name === selectedTab),
        });
        tab.type = 'button';
        tab.textContent = name;
        tab.addEventListener('click', () => selectTab(name));
        tabs.append(tab);
      }
    } else {
      for (const feature of features) {
        const tab = make('button', 'p-tab', {
          role: 'tab',
          'data-testid': `nav-${feature.id}`,
          'aria-selected': String(feature.id === current),
        });
        tab.type = 'button';
        tab.textContent = feature.title;
        tab.addEventListener('click', () => show(feature.id));
        tabs.append(tab);
      }
    }
  }
  arrowKeys(tabs, '.p-tab');

  // The command row (workspace only).
  const ribbon = make('div', 'p-ribbon', { role: 'toolbar', 'aria-label': 'Commands' });
  arrowKeys(ribbon, '.p-btn');

  function commandControl(command: Command, className: string, testid: string): HTMLButtonElement {
    const control = make('button', className, { 'data-cmd': command.id, 'data-testid': testid });
    control.type = 'button';
    control.append(icon(command.icon), Object.assign(make('span'), { textContent: command.label }));
    if (command.kind !== 'button') control.setAttribute('aria-pressed', String(command.pressed?.(ctx) ?? false));
    const reason = command.enabled(ctx);
    if (reason !== true) {
      control.setAttribute('aria-disabled', 'true');
      control.title = reason;
    }
    control.addEventListener('click', () => {
      runCommand(command, ctx);
    });
    return control;
  }

  const navTestId = (command: Command) =>
    command.id.startsWith('view.') ? `nav-${command.id.slice(5)}` : `cmd-${command.id}`;

  function drawRibbon(): void {
    ribbon.replaceChildren();
    const here = commands.filter((c) => c.tab === selectedTab && c.priority !== 'overflow');
    for (const group of [...new Set(here.map((c) => c.group))]) {
      const box = make('div', 'p-ribbon-group', { role: 'group', 'aria-label': group });
      for (const command of here.filter((c) => c.group === group)) {
        const low = command.priority === 'low' ? ' p-low' : '';
        box.append(commandControl(command, `p-btn p-btn-quiet p-btn-compact${low}`, navTestId(command)));
      }
      ribbon.append(box);
    }
    const more = make('button', 'p-btn p-btn-quiet p-btn-compact p-btn-icon', {
      'aria-label': 'More commands',
      title: 'More commands',
      'data-testid': 'ribbon-more',
    });
    more.type = 'button';
    more.append(icon('more'));
    more.addEventListener('click', () => sheet.open());
    ribbon.append(more);
  }

  function selectTab(name: string): void {
    selectedTab = name;
    for (const tab of tabs.querySelectorAll<HTMLElement>('.p-tab')) {
      tab.setAttribute('aria-selected', String(tab.textContent === name));
    }
    drawRibbon();
  }

  // The phone bottom bar.
  const bottom = make('nav', 'p-bottombar', { 'aria-label': 'Main commands' });
  function barItem(label: string, iconName: string, testid: string): HTMLButtonElement {
    const item = make('button', 'p-bottombar-item', { 'data-testid': testid });
    item.type = 'button';
    item.append(icon(iconName), document.createTextNode(label));
    return item;
  }
  function moreItem(): HTMLButtonElement {
    const more = barItem('More', 'more', 'bar-more');
    more.setAttribute('aria-label', 'More commands');
    more.addEventListener('click', () => sheet.open());
    return more;
  }
  function drawBottomBar(): boolean {
    bottom.replaceChildren();
    if (workspace) {
      for (const command of commands.filter((c) => c.phone === 'bar').slice(0, BAR_COMMANDS)) {
        const item = barItem(command.label, command.icon, `bar-${command.id.replace(/^view\./, '')}`);
        item.dataset.cmd = command.id;
        if (command.kind !== 'button') item.setAttribute('aria-pressed', String(command.pressed?.(ctx) ?? false));
        item.addEventListener('click', () => {
          runCommand(command, ctx);
        });
        bottom.append(item);
      }
      bottom.append(moreItem());
      return true;
    }
    if (features.length < 2) return false;
    const shown = features.length > BAR_MAX ? features.slice(0, BAR_MAX - 1) : features;
    for (const feature of shown) {
      const item = barItem(feature.title, feature.icon ?? 'app', `bar-${feature.id}`);
      item.dataset.feature = feature.id;
      item.addEventListener('click', () => show(feature.id));
      bottom.append(item);
    }
    if (features.length > BAR_MAX) bottom.append(moreItem());
    return true;
  }

  function syncState(): void {
    for (const tab of tabs.querySelectorAll<HTMLElement>('.p-tab')) {
      if (!workspace) tab.setAttribute('aria-selected', String(tab.dataset.testid === `nav-${current}`));
    }
    for (const item of bottom.querySelectorAll<HTMLElement>('[data-feature]')) {
      if (item.dataset.feature === current) item.setAttribute('aria-current', 'page');
      else item.removeAttribute('aria-current');
    }
    for (const control of app.querySelectorAll<HTMLElement>('[data-cmd][aria-pressed]')) {
      const command = commands.find((c) => c.id === control.dataset.cmd);
      if (command?.pressed) control.setAttribute('aria-pressed', String(command.pressed(ctx)));
    }
  }

  function show(id: string): void {
    const feature = features.find((f) => f.id === id);
    if (!feature) return;
    if (typeof unmountFeature === 'function') unmountFeature();
    view.replaceChildren();
    current = id;
    unmountFeature = feature.mount(view);
    syncState();
  }

  document.addEventListener('keydown', (event) => {
    if (workspace && matchShortcut(event, 'Ctrl+K')) {
      event.preventDefault();
      sheet.open();
      return;
    }
    const hit = commands.find((c) => c.shortcut && matchShortcut(event, c.shortcut));
    if (hit && runCommand(hit, ctx)) event.preventDefault();
  });

  // Assemble.
  selectedTab = tabNames[0] ?? '';
  drawTabs();
  if (workspace) {
    drawRibbon();
    app.append(ribbon);
  }
  const body = make('div', 'p-body');
  body.append(view);
  app.append(body);
  if (drawBottomBar()) app.append(bottom);
  root.replaceChildren(app);

  if (features.length > 0) show(features[0].id);
  else
    view.append(
      emptyState({ title: 'Nothing here yet', message: 'This app has no sections. Add one to see it here.' }),
    );
}
