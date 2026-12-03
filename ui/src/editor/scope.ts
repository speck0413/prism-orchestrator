// Which keys belong to a focused document editor. The shell's window-level shortcut handlers ask here first, so a
// key the editor claims is never also taken by the app (Ctrl+B is not the Project panel, Esc is not "close Settings").

/** Put this attribute on the root of every document editor. */
export const EDITOR_ATTR = 'data-doc-editor';

/** The keys a focused editor keeps for itself even when it has nothing to do with them yet. */
function claimedByEditor(e: KeyboardEvent): boolean {
  if (e.key === 'Escape') return true;
  const mod = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  return mod && !e.altKey && (key === 'b' || key === 'k' || key === 'e');
}

/** True when a shell-level shortcut handler must leave this event alone. */
export function shellShouldIgnore(e: KeyboardEvent): boolean {
  if (e.defaultPrevented) return true;
  const target = e.target;
  if (target instanceof Element && target.closest(`[${EDITOR_ATTR}]`) !== null) return claimedByEditor(e);
  return false;
}
