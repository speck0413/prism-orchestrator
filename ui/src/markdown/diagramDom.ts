// The two small pieces of diagram drawing the editor's widgets share with the renderer. Kept in this folder
// because it is the only place allowed to insert markup: the string passed to `setDiagramSvg` is the result of
// `renderDiagram`, which has already been through the SVG sanitiser (sanitize.ts).
import type { DiagramResult } from './mermaid';

/** One plain sentence for the parser messages we can map; otherwise a generic line. */
export function plainSentence(message: string): string {
  if (/maxTextSize|Maximum text size/i.test(message)) return 'The diagram is too large to draw';
  if (/maxEdges|Maximum edges/i.test(message)) return 'The diagram has too many connections to draw';
  if (/Expecting 'SQE'|got 'PS'|Unterminated|EOF/i.test(message)) return 'A box is opened with [ and never closed';
  return 'The diagram text could not be understood';
}

/** Put a sanitised drawing into `host`. Only the `svg` member of a successful `renderDiagram` result is accepted. */
export function setDiagramSvg(host: HTMLElement, result: Extract<DiagramResult, { svg: string }>): void {
  host.innerHTML = result.svg;
}
