import { isDesktopRuntime } from './prismClient';

export interface PickFolderOptions {
  title?: string;
  /** Where the dialog opens; the person's Documents folder when unset. */
  defaultPath?: string;
}

type PreviewPicker = (options: PickFolderOptions) => string | null | Promise<string | null>;

/** For tests (browser preview and the desktop UAT): `window.__PRISM_PICK_FOLDER = (opts) => '/some/folder'` stands in for the OS dialog. */
function previewPicker(): PreviewPicker | null {
  if (typeof window === 'undefined') return null;
  const hook = (window as unknown as { __PRISM_PICK_FOLDER?: PreviewPicker }).__PRISM_PICK_FOLDER;
  return typeof hook === 'function' ? hook : null;
}

/** Whether a folder dialog can open here: the desktop app, or a preview with a stand-in. */
export function canPickFolder(): boolean {
  return isDesktopRuntime() || previewPicker() !== null;
}

/**
 * Open the operating system's folder dialog. Returns the chosen folder, or null when the person
 * cancels. In the browser preview there is no dialog: it uses the test stand-in when one is set,
 * and otherwise returns null so the caller falls back to its path box.
 */
export async function pickFolder(options: PickFolderOptions = {}): Promise<string | null> {
  // The test stand-in wins everywhere, so the real app's code path can be driven without a
  // native dialog (the desktop UAT sets it).
  const hook = previewPicker();
  if (hook) {
    const picked = await hook(options);
    return picked && picked.trim() ? picked : null;
  }
  if (!isDesktopRuntime()) return null;
  const [{ open }, { invoke }] = await Promise.all([
    import('@tauri-apps/plugin-dialog'),
    import('@tauri-apps/api/core'),
  ]);
  const defaultPath =
    options.defaultPath || (await invoke<string>('default_projects_folder').catch(() => undefined));
  const picked = await open({
    directory: true,
    multiple: false,
    title: options.title,
    defaultPath,
  });
  return typeof picked === 'string' && picked ? picked : null;
}
