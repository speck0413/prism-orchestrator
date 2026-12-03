// When do formatting marks show? (design spec I2, general rules 1, 2 and 4.) Pure functions over positions, so a
// table-driven test can import them without a browser.

export interface RevealContext {
  /** The editor has keyboard focus. Without it nothing is revealed (rule 4). */
  focused: boolean;
  /** Every selection range; the caret is an empty range. */
  ranges: readonly { from: number; to: number }[];
  /** Start and end of the line the head (the moving end of the main selection) is on. */
  headLine: { from: number; to: number };
}

/** A construct is touched when any part of the selection lies inside it or on either edge (rule 1). */
export function touches(ctx: RevealContext, from: number, to: number): boolean {
  if (!ctx.focused) return false;
  return ctx.ranges.some((r) => r.from <= to && r.to >= from);
}

/** Line marks (a heading's `#`, a quote's `>`, a rule) show while the head is on their line (rule 2). */
export function onHeadLine(ctx: RevealContext, pos: number): boolean {
  return ctx.focused && pos >= ctx.headLine.from && pos <= ctx.headLine.to;
}
