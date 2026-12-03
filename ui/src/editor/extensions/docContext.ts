// What the editor's widgets need to know about the document they sit in. Supplied by the file editor.
import { Facet } from '@codemirror/state';

export interface DocContext {
  /** Project-relative path of the document ("docs/PRD.md"). Pictures and links are relative to its folder. */
  path: string;
  /** Read a project picture as a data: URL (the size-capped backend command). Rejects when it is refused. */
  readImage: (relativePath: string) => Promise<string>;
}

const NONE: DocContext = { path: '', readImage: () => Promise.reject(new Error('pictures are not available')) };

export const docContext = Facet.define<DocContext, DocContext>({
  combine: (values) => values[0] ?? NONE,
});
