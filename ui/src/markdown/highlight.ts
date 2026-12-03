// One code highlighter for the renderer and, later, the editor: Lezer parsers from @codemirror/language-data,
// each loaded on demand, and the class highlighter's `tok-*` names. Text goes in as text nodes only.
import { highlightTree, classHighlighter } from '@lezer/highlight';
import { LanguageDescription } from '@codemirror/language';
import { languages } from '@codemirror/language-data';

export function findLanguage(name: string): LanguageDescription | null {
  return name ? LanguageDescription.matchLanguageName(languages, name, true) : null;
}

/** Highlight `code` into `target` (replacing its children). Leaves plain text when the language is unknown. */
export async function highlightInto(target: HTMLElement, code: string, lang: string): Promise<void> {
  const description = findLanguage(lang);
  if (!description) return;
  let support;
  try {
    support = await description.load();
  } catch {
    return;
  }
  const tree = support.language.parser.parse(code);
  const nodes: Node[] = [];
  let pos = 0;
  highlightTree(tree, classHighlighter, (from, to, classes) => {
    if (from > pos) nodes.push(document.createTextNode(code.slice(pos, from)));
    const span = document.createElement('span');
    span.className = classes;
    span.textContent = code.slice(from, to);
    nodes.push(span);
    pos = to;
  });
  if (pos < code.length) nodes.push(document.createTextNode(code.slice(pos)));
  target.replaceChildren(...nodes);
}
