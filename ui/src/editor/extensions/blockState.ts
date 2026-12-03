// Small pieces of editor state that the block widgets (code, callouts, tables, pictures, diagrams) read.
import { StateEffect, StateField } from '@codemirror/state';
import { EditorView } from '@codemirror/view';

/** The editor gained or lost keyboard focus. Nothing is revealed without focus (design spec I2, rule 4). */
export const focusEffect = StateEffect.define<boolean>();

export const focusField = StateField.define<boolean>({
  create: () => false,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(focusEffect)) return e.value;
    return value;
  },
});

export const focusTracker = [
  focusField,
  EditorView.focusChangeEffect.of((_state, focusing) => focusEffect.of(focusing)),
];

/** Fold or unfold the callout whose title line starts at `pos`. */
export const setCalloutFold = StateEffect.define<{ pos: number; folded: boolean }>({
  map: (v, changes) => ({ pos: changes.mapPos(v.pos), folded: v.folded }),
});

/** What the person chose for each foldable callout, keyed by the start of its title line; the document's `+` or `-` is the default. */
export const calloutFolds = StateField.define<Map<number, boolean>>({
  create: () => new Map(),
  update(value, tr) {
    let next = value;
    if (tr.docChanged) next = new Map([...value].map(([pos, folded]) => [tr.changes.mapPos(pos), folded]));
    for (const e of tr.effects) {
      if (e.is(setCalloutFold)) {
        next = new Map(next);
        next.set(e.value.pos, e.value.folded);
      }
    }
    return next;
  },
});

/** The line (counted from the first line of the diagram text) where the drawing failed, for the wavy underline. */
export const setDiagramError = StateEffect.define<{ pos: number; line: number | null }>({
  map: (v, changes) => ({ pos: changes.mapPos(v.pos), line: v.line }),
});

export const diagramError = StateField.define<{ pos: number; line: number } | null>({
  create: () => null,
  update(value, tr) {
    let next = value && tr.docChanged ? { pos: tr.changes.mapPos(value.pos), line: value.line } : value;
    for (const e of tr.effects) if (e.is(setDiagramError)) next = e.value.line ? { pos: e.value.pos, line: e.value.line } : null;
    return next;
  },
});
