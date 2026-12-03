import { WidgetType } from '@codemirror/view';

/** A dot in the place of a list marker (`-`, `*` or `+`). Clicking it puts the caret there, which shows the marker. */
export class BulletWidget extends WidgetType {
  eq(): boolean {
    return true;
  }
  toDOM(): HTMLElement {
    const el = document.createElement('span');
    el.className = 'cm-lp-bullet';
    el.textContent = '•';
    return el;
  }
  ignoreEvent(): boolean {
    return false;
  }
}
