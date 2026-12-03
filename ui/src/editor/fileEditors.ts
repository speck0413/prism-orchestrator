// The open document editors, by file path, so the app can ask one to save (the "Save your changes?" dialog).
export interface FileEditorHandle {
  /** Writes the buffer; false when it was not written (a conflict, or the write failed). */
  save: () => Promise<boolean>;
}

const handles = new Map<string, FileEditorHandle>();

export function registerFileEditor(path: string, handle: FileEditorHandle): () => void {
  handles.set(path, handle);
  return () => {
    if (handles.get(path) === handle) handles.delete(path);
  };
}

export function saveFileEditor(path: string): Promise<boolean> {
  const handle = handles.get(path);
  return handle ? handle.save() : Promise.resolve(false);
}
