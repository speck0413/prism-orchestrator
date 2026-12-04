/** The ribbon's File › Save reaches the open editor (which owns its text) through this window event. */
export const FILE_SAVE_EVENT = 'prism:file-save';

/** A double-click on a file in the Project panel: the editor that shows should take focus once the click is over. */
export const FOCUS_EDITOR_EVENT = 'prism:focus-editor';

/** True for files the document editor opens; every other file keeps the code editor. */
export function isDocumentFile(file: { relative_path: string; language: string }): boolean {
  return file.language === 'markdown' || /\.(md|markdown)$/i.test(file.relative_path);
}

/** The status bar's mode menu asks the open editor to change mode: `detail` is the new `DocMode`. */
export const DOC_MODE_EVENT = 'prism:doc-mode';
