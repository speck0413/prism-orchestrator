// Opening a link from the editor: Ctrl+click (Cmd+click on a Mac) goes through the same address policy as the
// formatted text (urlPolicy), so a blocked scheme never leaves the app. A plain click only places the caret.
import { syntaxTree } from '@codemirror/language';
import type { SyntaxNode } from '@lezer/common';
import { EditorView } from '@codemirror/view';
import type { Extension } from '@codemirror/state';
import { classifyLink, dirOf, openExternal } from '../../markdown/urlPolicy';

export interface LinkConfig {
  /** Project-relative path of the document, so a relative link resolves from its folder. */
  path: () => string;
  /** Open a project file (and optionally a heading) in the app. */
  openFile: () => ((path: string, fragment: string) => void) | undefined;
}

/** The address of the link at a position, or null. */
export function linkAt(view: EditorView, pos: number): string | null {
  for (let n: SyntaxNode | null = syntaxTree(view.state).resolveInner(pos, 0); n; n = n.parent) {
    if (n.name === 'Link' || n.name === 'Autolink') {
      const u = n.getChild('URL');
      return u ? view.state.sliceDoc(u.from, u.to) : null;
    }
    if (n.name === 'URL') return view.state.sliceDoc(n.from, n.to);
  }
  return null;
}

export function linkOpener(cfg: LinkConfig): Extension {
  return EditorView.domEventHandlers({
    // On mousedown: the click that follows never arrives once the marks appear and the clicked text is redrawn.
    mousedown(e, view) {
      if (!(e.ctrlKey || e.metaKey) || e.button !== 0) return false;
      const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
      if (pos === null) return false;
      const href = linkAt(view, pos);
      if (!href) return false;
      const action = classifyLink(href, dirOf(cfg.path()));
      if (action.kind === 'external') void openExternal(action.url);
      else if (action.kind === 'project') cfg.openFile()?.(action.path, action.fragment);
      e.preventDefault();
      return true;
    },
  });
}
