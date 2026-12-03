import { WidgetType } from '@codemirror/view';

/** A horizontal rule drawn in place of `---`. */
export class RuleWidget extends WidgetType {
  eq(): boolean {
    return true;
  }
  toDOM(): HTMLElement {
    const el = document.createElement('span');
    el.className = 'cm-lp-rule';
    return el;
  }
  ignoreEvent(): boolean {
    return false;
  }
}
