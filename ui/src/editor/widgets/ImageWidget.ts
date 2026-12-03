import { EditorView, WidgetType } from '@codemirror/view';
import { classifyLink, dirOf, openExternal } from '../../markdown/urlPolicy';
import { docContext } from '../extensions/docContext';
import { icon } from './icons';

/** Pictures already read from the project this session (the backend command is size-capped, and so is this). */
const loaded = new Map<string, Promise<string>>();
const LOADED_LIMIT = 24;

function readOnce(key: string, read: () => Promise<string>): Promise<string> {
  let p = loaded.get(key);
  if (!p) {
    p = read();
    p.catch(() => loaded.delete(key));
    loaded.set(key, p);
    if (loaded.size > LOADED_LIMIT) loaded.delete(loaded.keys().next().value as string);
  }
  return p;
}

function chip(text: string, detail?: string): HTMLElement {
  const el = document.createElement('span');
  el.className = 'cm-lp-imgchip';
  const label = document.createElement('span');
  label.textContent = text;
  el.append(icon('image', 14), label);
  if (detail) {
    const d = document.createElement('span');
    d.className = 'cm-lp-imgchip-detail';
    d.textContent = detail;
    el.appendChild(d);
  }
  return el;
}

/** A picture: from the project through the backend, or - for an address on the internet - only its alt text and
 *  address, because the app never fetches a remote image (design spec K4). `block` puts it under its source line. */
export class ImageWidget extends WidgetType {
  constructor(readonly alt: string, readonly url: string, readonly block: boolean) {
    super();
  }
  eq(other: ImageWidget): boolean {
    return other.alt === this.alt && other.url === this.url && other.block === this.block;
  }
  toDOM(view: EditorView): HTMLElement {
    const ctx = view.state.facet(docContext);
    const wrap = document.createElement(this.block ? 'div' : 'span');
    wrap.className = this.block ? 'cm-lp-img cm-lp-img-block' : 'cm-lp-img';
    wrap.setAttribute('data-testid', 'doc-image');
    const action = classifyLink(this.url, dirOf(ctx.path));
    if (action.kind === 'external') {
      const host = (() => {
        try {
          return new URL(action.url).hostname;
        } catch {
          return action.url;
        }
      })();
      wrap.dataset.state = 'remote';
      const c = chip(`Picture from ${host}`, this.alt ? `${this.alt} · ${action.url}` : action.url);
      const open = document.createElement('button');
      open.type = 'button';
      open.className = 'cm-lp-linkbtn';
      open.textContent = 'Open in browser';
      open.addEventListener('mousedown', (e) => e.preventDefault());
      open.addEventListener('click', () => void openExternal(action.url));
      c.appendChild(open);
      wrap.appendChild(c);
    } else if (action.kind === 'project') {
      wrap.dataset.state = 'loading';
      wrap.appendChild(chip(this.alt || 'Picture', 'Loading…'));
      void readOnce(action.path, () => ctx.readImage(action.path)).then(
        (dataUrl) => {
          const img = document.createElement('img');
          img.alt = this.alt;
          img.className = 'cm-lp-img-pic';
          img.addEventListener('load', () => view.requestMeasure());
          img.addEventListener('error', () => {
            wrap.dataset.state = 'failed';
            wrap.replaceChildren(chip(this.alt || 'Picture', 'This picture could not be shown'));
            view.requestMeasure();
          });
          img.src = dataUrl;
          wrap.dataset.state = 'shown';
          wrap.replaceChildren(img);
          view.requestMeasure();
        },
        () => {
          wrap.dataset.state = 'refused';
          wrap.replaceChildren(chip(this.alt || 'Picture', `Not shown: ${action.path}`));
          view.requestMeasure();
        },
      );
    } else {
      wrap.dataset.state = 'refused';
      const why = action.kind === 'blocked' ? action.reason : 'not a picture address';
      wrap.appendChild(chip(this.alt || 'Picture', `Not shown: ${why}`));
    }
    return wrap;
  }
  ignoreEvent(event: Event): boolean {
    return (event.target as HTMLElement | null)?.closest?.('button') != null;
  }
}
