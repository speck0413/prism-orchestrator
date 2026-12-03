// Inline formatted text for the editor's widgets (a table cell). The markup comes from the renderer and has
// been through the sanitiser; this is the one place in the editor that puts it into the page.
import { renderMarkdown } from './render';

export function setInlineMarkdown(el: HTMLElement, source: string, baseDir: string): void {
  el.innerHTML = renderMarkdown(source, { variant: 'inline', baseDir });
}
