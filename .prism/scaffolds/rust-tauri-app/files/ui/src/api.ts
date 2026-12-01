import { invoke } from '@tauri-apps/api/core';

/** Call a backend feature through the registry (the only place the UI talks to Tauri). */
export function callFeature<T = unknown>(feature: string, command: string, args?: unknown): Promise<T> {
  return invoke<T>('call_feature', { feature, command, args });
}
