/** The ribbon's File › Save reaches the open editor (which owns its text) through this window event. */
export const FILE_SAVE_EVENT = 'prism:file-save';

/** True for files the document editor opens; every other file keeps the code editor. */
export function isDocumentFile(file: { relative_path: string; language: string }): boolean {
  return file.language === 'markdown' || /\.(md|markdown)$/i.test(file.relative_path);
}
