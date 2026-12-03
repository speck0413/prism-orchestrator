// What the selection already has, for the pressed state of the ribbon buttons. Kept apart from the edit code so the
// app shell can read it without loading CodeMirror.
export interface DocMarks {
  bold: boolean;
  italic: boolean;
  strike: boolean;
  code: boolean;
  link: boolean;
  /** 0 is normal text. */
  heading: number;
  bullets: boolean;
  numbers: boolean;
  tasks: boolean;
  quote: boolean;
  /** The caret line is a task (Ctrl+L can tick it). */
  taskLine: boolean;
  inTable: boolean;
}

export const NO_MARKS: DocMarks = {
  bold: false,
  italic: false,
  strike: false,
  code: false,
  link: false,
  heading: 0,
  bullets: false,
  numbers: false,
  tasks: false,
  quote: false,
  taskLine: false,
  inTable: false,
};

