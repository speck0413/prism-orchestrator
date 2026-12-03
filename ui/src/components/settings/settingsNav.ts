// Moving around Settings from anywhere: a place that cannot import the page (the model picker's
// "Change it in Settings" link) asks the shell to open it; the page reads which section to show.
export type SettingsSectionId =
  | 'ai'
  | 'spending'
  | 'permissions'
  | 'flow'
  | 'prompts'
  | 'window'
  | 'advanced';

/** Ask the shell to open Settings, at `section` when given. */
export const OPEN_SETTINGS_EVENT = 'prism:open-settings';
/** The page is already open: show this section. */
export const SETTINGS_SECTION_EVENT = 'prism:settings-section';

let pending: SettingsSectionId | null = null;

export function openSettingsAt(section: SettingsSectionId) {
  window.dispatchEvent(new CustomEvent(OPEN_SETTINGS_EVENT, { detail: section }));
}

/** The shell opened Settings (or it is open): remember the section for a page about to mount, and tell one that is showing. */
export function requestSettingsSection(section: SettingsSectionId) {
  pending = section;
  window.dispatchEvent(new CustomEvent(SETTINGS_SECTION_EVENT, { detail: section }));
}

export function takePendingSettingsSection(): SettingsSectionId | null {
  const section = pending;
  pending = null;
  return section;
}
