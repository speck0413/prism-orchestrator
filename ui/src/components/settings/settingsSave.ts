// One save for the whole Settings page. The page registers how it saves; the shell (the ribbon,
// the "Save your changes?" ask) calls it without knowing what is on the page.

/** The page's entry in the shell's list of unsaved things (next to the open documents). */
export const SETTINGS_DIRTY_KEY = ':settings';

let saver: (() => Promise<boolean>) | null = null;

/** The page says how it saves (true = saved, false = it could not: it stays open and explains). */
export function registerSettingsSaver(fn: (() => Promise<boolean>) | null) {
  saver = fn;
}

export async function saveSettingsPage(): Promise<boolean> {
  return saver ? saver() : true;
}
