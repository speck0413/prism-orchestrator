// The More sheet (UI-32) and the command palette (UI-26) are one dialog: every command of the
// registry under its tab name, a search field on top, arrow keys to move, Enter to run, Esc to close.
// On a phone it rises from the bottom edge; on a wide window it is a centred panel.
import { icon } from './icons';
import { runCommand, type Command, type CommandContext } from './commands';

function matches(command: Command, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return `${command.label} ${command.tab} ${command.group}`.toLowerCase().includes(needle);
}

export interface Sheet {
  open(): void;
  close(): void;
  /** Redraw after the registry or the context changed. */
  refresh(): void;
  element: HTMLDialogElement;
}

export function createSheet(getCommands: () => Command[], ctx: CommandContext): Sheet {
  const dialog = document.createElement('dialog');
  dialog.className = 'p-sheet';
  dialog.setAttribute('aria-labelledby', 'p-sheet-title');
  dialog.setAttribute('data-testid', 'more-sheet');

  const head = document.createElement('div');
  head.className = 'p-dialog-head';
  const title = document.createElement('h2');
  title.id = 'p-sheet-title';
  title.textContent = 'All commands';
  const close = document.createElement('button');
  close.type = 'button';
  close.className = 'p-btn p-btn-quiet';
  close.textContent = 'Close';
  close.addEventListener('click', () => dialog.close());
  head.append(title, close);

  const body = document.createElement('div');
  body.className = 'p-dialog-body';
  const field = document.createElement('div');
  field.className = 'p-field';
  const label = document.createElement('label');
  label.className = 'p-sr-only';
  label.htmlFor = 'p-sheet-search';
  label.textContent = 'Search commands';
  const search = document.createElement('input');
  search.id = 'p-sheet-search';
  search.className = 'p-input';
  search.type = 'search';
  search.placeholder = 'Search commands';
  search.enterKeyHint = 'search';
  search.autocomplete = 'off';
  field.append(label, search);
  const menu = document.createElement('div');
  menu.className = 'p-menu';
  menu.setAttribute('role', 'menu');
  body.append(field, menu);
  dialog.append(head, body, document.createElement('div'));

  const items = (): HTMLButtonElement[] => [...menu.querySelectorAll<HTMLButtonElement>('.p-menu-item')];

  function draw(): void {
    menu.replaceChildren();
    let tab = '';
    for (const command of getCommands().filter((c) => matches(c, search.value))) {
      if (command.tab !== tab) {
        tab = command.tab;
        const heading = document.createElement('div');
        heading.className = 'p-menu-heading';
        heading.textContent = tab;
        menu.append(heading);
      }
      const reason = command.enabled(ctx);
      const item = document.createElement('button');
      item.type = 'button';
      item.className = 'p-menu-item';
      item.setAttribute('role', 'menuitem');
      item.dataset.cmd = command.id;
      item.append(icon(command.icon, 'p-icon'), document.createTextNode(command.label));
      if (command.shortcut) {
        const kbd = document.createElement('span');
        kbd.className = 'p-kbd p-wide-only';
        kbd.textContent = command.shortcut;
        item.append(kbd);
      }
      if (reason !== true) {
        item.setAttribute('aria-disabled', 'true');
        item.title = reason;
      }
      item.addEventListener('click', () => {
        if (runCommand(command, ctx)) dialog.close();
      });
      menu.append(item);
    }
    if (!menu.firstChild) {
      const none = document.createElement('p');
      none.className = 'p-secondary';
      none.textContent = 'No command matches. Try another word.';
      menu.append(none);
    }
  }

  search.addEventListener('input', draw);
  dialog.addEventListener('keydown', (event) => {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    const list = items();
    if (!list.length) return;
    const at = list.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === 'ArrowDown' ? (at + 1) % list.length : (at <= 0 ? list.length : at) - 1;
    list[next].focus();
    event.preventDefault();
  });
  search.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') items()[0]?.click();
  });

  document.body.append(dialog);
  return {
    element: dialog,
    open() {
      search.value = '';
      draw();
      dialog.showModal();
      // A phone would raise its keyboard over the list; people there tap the field themselves.
      if (!matchMedia('(pointer: coarse)').matches) search.focus();
    },
    close: () => dialog.close(),
    refresh: draw,
  };
}
