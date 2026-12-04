// The two choices of the app that every screen reads. The shell is chosen by the planner from the
// specification's "Design" section: simple (one job, up to 5 sections), workspace (a document or a
// project with a command row and a command palette) or data (collections of records).
export type ShellKind = 'simple' | 'workspace' | 'data';

export const APP_NAME = '{{project_lit}}';
export const SHELL: ShellKind = '{{shell}}';
