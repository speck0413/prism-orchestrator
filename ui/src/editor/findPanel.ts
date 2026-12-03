// The find bar (design spec I6): search box, "3 of 12", previous and next, match case, whole word, regular
// expression, and a replace row with Replace and Replace all. Plain DOM, because CodeMirror owns the panel's
// lifetime. It is shown at the top right of the editor by the theme.
import type { EditorView, Panel, ViewUpdate } from '@codemirror/view';
import {
  SearchQuery,
  closeSearchPanel,
  findNext,
  findPrevious,
  getSearchQuery,
  openSearchPanel,
  replaceAll,
  replaceNext,
  searchPanelOpen,
  setSearchQuery,
} from '@codemirror/search';
import type { Command } from '@codemirror/view';

const MAX_COUNTED = 5000;

interface PanelHandle {
  showReplace: (on: boolean) => void;
}
const handles = new WeakMap<EditorView, PanelHandle>();
const replaceWanted = new WeakSet<EditorView>();

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string> = {},
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
  if (text !== undefined) node.textContent = text;
  return node;
}

export function createFindPanel(view: EditorView): Panel {
  const dom = el('div', { class: 'doc-find', 'data-testid': 'doc-find-bar', role: 'search' });
  const findRow = el('div', { class: 'doc-find-row' });
  const replaceRow = el('div', { class: 'doc-find-row' });

  const search = el('input', {
    type: 'text',
    'main-field': 'true',
    'data-testid': 'doc-find-input',
    'aria-label': 'Find',
    placeholder: 'Find',
    spellcheck: 'false',
  });
  const count = el('span', { class: 'doc-find-count', 'data-testid': 'doc-find-count', 'aria-live': 'polite' });
  const prev = el('button', { type: 'button', 'data-testid': 'doc-find-prev', title: 'Previous match (Shift+Enter)', 'aria-label': 'Previous match' }, '↑');
  const next = el('button', { type: 'button', 'data-testid': 'doc-find-next', title: 'Next match (Enter)', 'aria-label': 'Next match' }, '↓');
  const caseBtn = el('button', { type: 'button', 'data-testid': 'doc-find-case', title: 'Match case', 'aria-pressed': 'false' }, 'Aa');
  const wordBtn = el('button', { type: 'button', 'data-testid': 'doc-find-word', title: 'Whole word', 'aria-pressed': 'false' }, 'ab');
  const regexBtn = el('button', { type: 'button', 'data-testid': 'doc-find-regex', title: 'Regular expression', 'aria-pressed': 'false' }, '.*');
  const toggle = el('button', { type: 'button', 'data-testid': 'doc-find-toggle-replace', title: 'Show replace (Ctrl+H)', 'aria-label': 'Show replace', 'aria-expanded': 'false' }, '›');
  const close = el('button', { type: 'button', 'data-testid': 'doc-find-close', title: 'Close (Esc)', 'aria-label': 'Close find' }, '×');
  const replace = el('input', {
    type: 'text',
    'data-testid': 'doc-replace-input',
    'aria-label': 'Replace with',
    placeholder: 'Replace with',
    spellcheck: 'false',
  });
  const replaceOne = el('button', { type: 'button', 'data-testid': 'doc-replace-one' }, 'Replace');
  const replaceEvery = el('button', { type: 'button', 'data-testid': 'doc-replace-all' }, 'Replace all');

  findRow.append(toggle, search, count, prev, next, caseBtn, wordBtn, regexBtn, close);
  replaceRow.append(replace, replaceOne, replaceEvery);
  dom.append(findRow, replaceRow);

  const initial = getSearchQuery(view.state);
  search.value = initial.search;
  replace.value = initial.replace;
  const pressed = (b: HTMLElement) => b.getAttribute('aria-pressed') === 'true';
  const setPressed = (b: HTMLElement, on: boolean) => b.setAttribute('aria-pressed', String(on));
  setPressed(caseBtn, initial.caseSensitive);
  setPressed(wordBtn, initial.wholeWord);
  setPressed(regexBtn, initial.regexp);

  const showReplace = (on: boolean) => {
    replaceRow.style.display = on ? 'flex' : 'none';
    toggle.setAttribute('aria-expanded', String(on));
    toggle.textContent = on ? '⌄' : '›';
    toggle.title = on ? 'Hide replace' : 'Show replace (Ctrl+H)';
  };
  showReplace(replaceWanted.has(view));
  replaceWanted.delete(view);
  handles.set(view, { showReplace });

  const commit = () => {
    const query = new SearchQuery({
      search: search.value,
      replace: replace.value,
      caseSensitive: pressed(caseBtn),
      wholeWord: pressed(wordBtn),
      regexp: pressed(regexBtn),
    });
    if (!query.eq(getSearchQuery(view.state))) view.dispatch({ effects: setSearchQuery.of(query) });
  };

  const refreshCount = (state = view.state) => {
    const query = getSearchQuery(state);
    if (!query.search || !query.valid) {
      count.textContent = query.search && !query.valid ? 'Invalid' : '';
      return;
    }
    const sel = state.selection.main;
    let total = 0;
    let index = 0;
    const cursor = query.getCursor(state);
    for (let r = cursor.next(); !r.done; r = cursor.next()) {
      total += 1;
      if (r.value.from === sel.from && r.value.to === sel.to) index = total;
      if (total >= MAX_COUNTED) break;
    }
    count.textContent =
      total === 0 ? 'No results' : `${index > 0 ? index : '–'} of ${total}${total >= MAX_COUNTED ? '+' : ''}`;
  };
  refreshCount();

  const leave = () => {
    closeSearchPanel(view);
    view.focus();
  };
  const onKey = (e: KeyboardEvent, onEnter: Command) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      leave();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (e.shiftKey && onEnter === findNext) findPrevious(view);
      else onEnter(view);
    } else if ((e.ctrlKey || e.metaKey) && (e.key === 'f' || e.key === 'h')) {
      e.preventDefault();
      if (e.key === 'h') showReplace(true);
      (e.key === 'h' && e.target === search ? replace : (e.target as HTMLInputElement)).select();
    }
  };
  // Esc anywhere in the bar (a button, say) closes it and gives the caret back.
  dom.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      leave();
    }
  });
  search.addEventListener('keydown', (e) => onKey(e, findNext));
  replace.addEventListener('keydown', (e) => onKey(e, replaceNext));
  search.addEventListener('input', commit);
  replace.addEventListener('input', commit);
  for (const b of [caseBtn, wordBtn, regexBtn]) {
    b.addEventListener('click', () => {
      setPressed(b, !pressed(b));
      commit();
      search.focus();
    });
  }
  prev.addEventListener('click', () => findPrevious(view));
  next.addEventListener('click', () => findNext(view));
  replaceOne.addEventListener('click', () => replaceNext(view));
  replaceEvery.addEventListener('click', () => replaceAll(view));
  toggle.addEventListener('click', () => showReplace(replaceRow.style.display === 'none'));
  close.addEventListener('click', leave);

  return {
    dom,
    top: true,
    mount() {
      search.focus();
      search.select();
    },
    update(update: ViewUpdate) {
      const q = getSearchQuery(update.state);
      if (q.search !== search.value && document.activeElement !== search) search.value = q.search;
      if (q.replace !== replace.value && document.activeElement !== replace) replace.value = q.replace;
      refreshCount(update.state);
    },
    destroy() {
      handles.delete(view);
    },
  };
}

/** Ctrl+H: open the find bar with the replace row showing. */
export const openReplace: Command = (view) => {
  const handle = handles.get(view);
  if (handle && searchPanelOpen(view.state)) {
    handle.showReplace(true);
    openSearchPanel(view);
    return true;
  }
  replaceWanted.add(view);
  openSearchPanel(view);
  return true;
};
