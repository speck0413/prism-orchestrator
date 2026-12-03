import { EditorView, WidgetType } from '@codemirror/view';
import type { DiagramResult } from '../../markdown/mermaid';
import { setDiagramError } from '../extensions/blockState';
import { DiagramPane } from './DiagramPane';

const panes = new WeakMap<HTMLElement, DiagramPane>();

/** Scrolling past a diagram must not start a drawing for every one of them; wait a moment first. */
const FIRST_DRAW_MS = 60;
/** How long after the last keystroke the preview redraws (design spec J2). */
export const REDRAW_MS = 400;

/** The drawing in the place of a ```mermaid fence while the caret is elsewhere. Clicking it puts the caret in the fence. */
export class MermaidWidget extends WidgetType {
  constructor(readonly source: string, readonly dark: boolean) {
    super();
  }
  eq(other: MermaidWidget): boolean {
    return other.source === this.source && other.dark === this.dark;
  }
  get estimatedHeight(): number {
    return 160;
  }
  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement('div');
    wrap.className = 'cm-lp-dia';
    wrap.setAttribute('data-testid', 'doc-diagram');
    wrap.setAttribute('role', 'button');
    wrap.setAttribute('aria-label', 'Diagram. Click to edit its text');
    const pane = new DiagramPane(view, { showSource: true });
    panes.set(wrap, pane);
    const hint = document.createElement('span');
    hint.className = 'cm-lp-dia-hint';
    hint.textContent = 'Edit diagram';
    wrap.append(pane.el, hint);
    pane.show(this.source, this.dark, FIRST_DRAW_MS);
    wrap.addEventListener('mousedown', (e) => {
      e.preventDefault();
      const fence = view.posAtDOM(wrap);
      const line = view.state.doc.lineAt(fence);
      const target = line.number < view.state.doc.lines ? view.state.doc.line(line.number + 1).from : fence;
      view.dispatch({ selection: { anchor: target }, scrollIntoView: true });
      view.focus();
    });
    return wrap;
  }
  destroy(dom: HTMLElement): void {
    panes.get(dom)?.dispose();
  }
  ignoreEvent(): boolean {
    return true;
  }
}

/** The preview joined under a fence while the caret is inside it. It redraws a moment after typing stops and
 *  keeps the last good drawing, dimmed, beside the error box (design spec J2, J3). */
export class MermaidPreviewWidget extends WidgetType {
  constructor(readonly source: string, readonly dark: boolean) {
    super();
  }
  eq(other: MermaidPreviewWidget): boolean {
    return other.source === this.source && other.dark === this.dark;
  }
  get estimatedHeight(): number {
    return 160;
  }
  private build(view: EditorView, wrap: HTMLElement): DiagramPane {
    const report = (result: DiagramResult) => {
      // Not inside the update that is building this widget: the editor refuses a dispatch there.
      window.setTimeout(() => {
        try {
          view.dispatch({ effects: setDiagramError.of({ pos: view.posAtDOM(wrap), line: 'error' in result ? (result.line ?? 1) : null }) });
        } catch {
          /* the editor was closed meanwhile */
        }
      }, 0);
    };
    return new DiagramPane(view, { showSource: false, onResult: report });
  }
  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement('div');
    wrap.className = 'cm-lp-dia-preview';
    wrap.setAttribute('data-testid', 'doc-diagram-preview');
    const label = document.createElement('div');
    label.className = 'cm-lp-dia-label';
    label.textContent = 'Preview. It redraws a moment after you stop typing.';
    const pane = this.build(view, wrap);
    panes.set(wrap, pane);
    wrap.append(label, pane.el);
    pane.show(this.source, this.dark, FIRST_DRAW_MS);
    return wrap;
  }
  updateDOM(dom: HTMLElement): boolean {
    const pane = panes.get(dom);
    if (!pane) return false;
    pane.show(this.source, this.dark, REDRAW_MS);
    return true;
  }
  destroy(dom: HTMLElement): void {
    panes.get(dom)?.dispose();
  }
  ignoreEvent(): boolean {
    return true;
  }
}
