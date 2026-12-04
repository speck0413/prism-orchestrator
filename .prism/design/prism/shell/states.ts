// The four states of every view (UI-05): empty, loading, error, content, and the busy button.
// Plain DOM helpers that draw the shared classes of base.css. Words are the caller's: plain,
// sentence case, no internal text (UI-83).
import { icon, type IconName } from './icons';

function button(label: string, run: () => void, className = 'p-btn'): HTMLButtonElement {
  const el = document.createElement('button');
  el.type = 'button';
  el.className = className;
  el.textContent = label;
  el.addEventListener('click', run);
  return el;
}

export interface StateAction {
  label: string;
  run(): void;
}

/** UI-48: a round icon, one sentence as a heading, one line of help, one primary button. */
export function emptyState(options: {
  title: string;
  message: string;
  icon?: IconName;
  action?: StateAction;
}): HTMLElement {
  const root = document.createElement('div');
  root.className = 'p-state';
  const badge = document.createElement('span');
  badge.className = 'p-state-icon';
  badge.append(icon(options.icon ?? 'app', 'p-icon'));
  const title = document.createElement('h3');
  title.textContent = options.title;
  const message = document.createElement('p');
  message.textContent = options.message;
  root.append(badge, title, message);
  if (options.action) root.append(button(options.action.label, options.action.run, 'p-btn p-btn-primary'));
  return root;
}

/** UI-49: shapes where content will appear, so nothing jumps when it arrives. */
export function loadingState(label: string, rows = 3): HTMLElement {
  const root = document.createElement('div');
  root.setAttribute('role', 'status');
  root.setAttribute('aria-label', label);
  root.style.display = 'grid';
  root.style.gap = 'var(--prism-space-2)';
  for (let i = 0; i < rows; i += 1) {
    const row = document.createElement('div');
    row.className = 'p-skeleton';
    root.append(row);
  }
  return root;
}

/** UI-50: what did not happen, one thing to do, the raw text only behind "Details". */
export function inlineError(options: {
  message: string;
  help?: string;
  action?: StateAction;
  details?: string;
}): HTMLElement {
  const root = document.createElement('div');
  root.className = 'p-inline-error';
  root.setAttribute('role', 'alert');
  const message = document.createElement('strong');
  message.textContent = options.message;
  root.append(message);
  if (options.help) {
    const help = document.createElement('span');
    help.textContent = options.help;
    root.append(help);
  }
  if (options.action) {
    const row = document.createElement('div');
    row.append(button(options.action.label, options.action.run));
    root.append(row);
  }
  if (options.details) {
    const details = document.createElement('details');
    const summary = document.createElement('summary');
    summary.textContent = 'Details';
    details.append(summary, document.createTextNode(options.details));
    root.append(details);
  }
  return root;
}

let toasts: HTMLElement | null = null;

/** UI-51: confirms something that already worked. One line, gone after about 3 s. Never an error. */
export function toast(message: string, options: { undo?: StateAction } = {}): void {
  if (!toasts) {
    toasts = document.createElement('div');
    toasts.className = 'p-toasts';
    toasts.setAttribute('role', 'status');
    document.body.append(toasts);
  }
  const item = document.createElement('div');
  item.className = 'p-toast';
  item.textContent = message;
  if (options.undo) {
    const undo = options.undo;
    item.append(
      button('Undo', () => {
        undo.run();
        item.remove();
      }, 'p-btn p-btn-quiet'),
    );
  }
  toasts.append(item);
  window.setTimeout(() => item.remove(), options.undo ? 6000 : 3000);
}

/**
 * UI-41: run `action` behind a button. At once the button is disabled, `aria-busy` and relabelled
 * (`busyLabel`, the "-ing" form: "Saving…") at the same width; a second press does nothing. It
 * returns to rest when the action ends, and the error (if any) is rethrown for the caller to show
 * with `inlineError`.
 */
export async function busy<T>(target: HTMLButtonElement, busyLabel: string, action: () => Promise<T>): Promise<T> {
  if (target.getAttribute('aria-busy') === 'true') throw new Error('already running');
  const label = target.textContent ?? '';
  target.style.minWidth = `${target.getBoundingClientRect().width}px`;
  target.setAttribute('aria-busy', 'true');
  target.disabled = true;
  target.textContent = busyLabel;
  try {
    return await action();
  } finally {
    target.textContent = label;
    target.disabled = false;
    target.removeAttribute('aria-busy');
    target.style.minWidth = '';
  }
}
