// The drawing area shared by the two diagram widgets. It owns its DOM, asks the shared lazy pipeline
// (`markdown/mermaid.ts`, through a dynamic import) to draw, keeps the last drawing that worked, and shows the
// designed error box (design spec J2, J3). Text goes in as text nodes; the drawing goes in through the
// markdown folder's one sanitised path.
import type { EditorView } from '@codemirror/view';
import { plainSentence, setDiagramSvg } from '../../markdown/diagramDom';
import type { DiagramResult } from '../../markdown/mermaid';
import { icon } from './icons';

/** Results seen this session, so moving the caret in and out redraws at once instead of flashing a placeholder. */
const seen = new Map<string, DiagramResult>();
const SEEN_LIMIT = 50;
const keyOf = (source: string, dark: boolean) => `${dark ? 'dark' : 'light'}|${source.length}|${source}`;

export interface PaneOptions {
  /** After an error, show the diagram text as a plain code block too (the caret is outside the fence). */
  showSource: boolean;
  /** Told after every drawing: the line of the mistake, or null when it drew. */
  onResult?: (result: DiagramResult) => void;
}

export class DiagramPane {
  readonly el: HTMLElement;
  private readonly drawing: HTMLElement;
  private readonly status: HTMLElement;
  private readonly errorBox: HTMLElement;
  private readonly sourceBox: HTMLElement;
  private timer: number | undefined;
  private seq = 0;
  private hasGood = false;
  private gone = false;

  constructor(private readonly view: EditorView, private readonly options: PaneOptions) {
    this.el = document.createElement('div');
    this.el.className = 'cm-lp-pane';
    this.status = document.createElement('div');
    this.status.className = 'cm-lp-pane-wait';
    this.status.setAttribute('role', 'status');
    this.drawing = document.createElement('div');
    this.drawing.className = 'cm-lp-pane-svg';
    this.drawing.setAttribute('data-testid', 'doc-diagram-svg');
    this.errorBox = document.createElement('div');
    this.errorBox.className = 'cm-lp-dia-error';
    this.errorBox.setAttribute('role', 'alert');
    this.errorBox.hidden = true;
    this.sourceBox = document.createElement('pre');
    this.sourceBox.className = 'cm-lp-dia-source';
    this.sourceBox.hidden = true;
    this.el.append(this.status, this.drawing, this.errorBox, this.sourceBox);
  }

  /** Draw `source`. `delay` waits that long first (scrolling past a diagram, or typing, should not start a drawing). */
  show(source: string, dark: boolean, delay: number): void {
    window.clearTimeout(this.timer);
    const seq = ++this.seq;
    const hit = seen.get(keyOf(source, dark));
    if (hit) {
      this.apply(hit, source);
      return;
    }
    if (!this.hasGood) this.setWaiting('Drawing the diagram…');
    this.timer = window.setTimeout(() => {
      import('../../markdown/mermaid')
        .then((m) => m.renderDiagram(source, dark ? 'dark' : 'light'))
        .then((result) => {
          seen.set(keyOf(source, dark), result);
          if (seen.size > SEEN_LIMIT) seen.delete(seen.keys().next().value as string);
          if (seq === this.seq && !this.gone) this.apply(result, source);
        })
        .catch(() => {
          if (seq === this.seq && !this.gone) this.unavailable(source, dark);
        });
    }, delay);
  }

  dispose(): void {
    this.gone = true;
    window.clearTimeout(this.timer);
  }

  private setWaiting(text: string | null): void {
    this.status.hidden = text === null;
    this.status.textContent = text ?? '';
  }

  private apply(result: DiagramResult, source: string): void {
    this.setWaiting(null);
    if ('svg' in result) {
      setDiagramSvg(this.drawing, result);
      this.drawing.hidden = false;
      this.drawing.classList.remove('cm-lp-stale');
      this.hasGood = true;
      this.errorBox.hidden = true;
      this.sourceBox.hidden = true;
    } else {
      // The parser can point one line past the end when the text stops in the middle of a statement.
      const line = result.line ? Math.min(result.line, source.split('\n').length) : undefined;
      this.fillError(result.error, line);
      this.drawing.hidden = !this.hasGood;
      this.drawing.classList.toggle('cm-lp-stale', this.hasGood);
      this.showSource(source);
    }
    this.options.onResult?.('error' in result ? { error: result.error, line: result.line ? Math.min(result.line, source.split('\n').length) : undefined } : result);
    this.view.requestMeasure();
  }

  private showSource(source: string): void {
    this.sourceBox.hidden = !this.options.showSource;
    if (this.options.showSource) this.sourceBox.textContent = source;
  }

  private fillError(message: string, line?: number): void {
    const body = document.createElement('div');
    const title = document.createElement('strong');
    title.textContent = line ? `This diagram has a mistake on line ${line}` : 'This diagram has a mistake';
    const sentence = document.createElement('div');
    sentence.textContent = plainSentence(message);
    const details = document.createElement('details');
    const summary = document.createElement('summary');
    summary.textContent = 'Details';
    const raw = document.createElement('pre');
    raw.textContent = message;
    details.append(summary, raw);
    body.append(title, sentence, details);
    this.errorBox.replaceChildren(icon('alert'), body);
    this.errorBox.setAttribute('data-testid', 'doc-diagram-error');
    this.errorBox.hidden = false;
  }

  private unavailable(source: string, dark: boolean): void {
    this.setWaiting(null);
    const body = document.createElement('div');
    const title = document.createElement('strong');
    title.textContent = 'Diagrams cannot be drawn right now';
    const retry = document.createElement('button');
    retry.type = 'button';
    retry.className = 'cm-lp-linkbtn';
    retry.textContent = 'Try again';
    retry.addEventListener('mousedown', (e) => e.preventDefault());
    retry.addEventListener('click', () => this.show(source, dark, 0));
    body.append(title, retry);
    this.errorBox.replaceChildren(icon('alert'), body);
    this.errorBox.setAttribute('data-testid', 'doc-diagram-unavailable');
    this.errorBox.hidden = false;
    this.drawing.hidden = !this.hasGood;
    this.showSource(source);
    this.view.requestMeasure();
  }
}
