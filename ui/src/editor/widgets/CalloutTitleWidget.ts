import { EditorView, WidgetType } from '@codemirror/view';
import { setCalloutFold } from '../extensions/blockState';
import { icon, type IconName } from './icons';

const ICON: Record<string, IconName> = { running: 'info', ok: 'check', needsYou: 'alert', error: 'error', waiting: 'info' };

/** The icon (and, for a callout that folds, the chevron) in the place of `> [!note]- `. When the callout has no
 *  title of its own the widget also shows the type's name as the title. */
export class CalloutTitleWidget extends WidgetType {
  constructor(
    readonly kind: string,
    readonly status: string,
    readonly label: string | null,
    readonly foldable: boolean,
    readonly folded: boolean,
  ) {
    super();
  }
  eq(o: CalloutTitleWidget): boolean {
    return o.kind === this.kind && o.status === this.status && o.label === this.label && o.foldable === this.foldable && o.folded === this.folded;
  }
  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement('span');
    wrap.className = 'cm-lp-cotitle';
    wrap.setAttribute('data-testid', 'doc-callout-title');
    wrap.append(icon(this.kind === 'tip' || this.kind === 'hint' ? 'tip' : (ICON[this.status] ?? 'info'), 18));
    if (this.foldable) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'cm-lp-fold';
      b.setAttribute('data-testid', 'doc-callout-fold');
      b.setAttribute('aria-expanded', String(!this.folded));
      b.setAttribute('aria-label', this.folded ? 'Open this note' : 'Fold this note');
      b.appendChild(icon(this.folded ? 'right' : 'down', 18));
      b.addEventListener('mousedown', (e) => e.preventDefault());
      b.addEventListener('click', () => {
        view.dispatch({ effects: setCalloutFold.of({ pos: view.posAtDOM(wrap), folded: !this.folded }) });
      });
      wrap.appendChild(b);
    }
    if (this.label !== null) {
      const t = document.createElement('strong');
      t.textContent = this.label;
      wrap.appendChild(t);
    }
    return wrap;
  }
  ignoreEvent(event: Event): boolean {
    return (event.target as HTMLElement | null)?.closest?.('button') != null;
  }
}
