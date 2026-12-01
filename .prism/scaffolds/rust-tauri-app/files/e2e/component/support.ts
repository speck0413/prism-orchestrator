import type { Page } from '@playwright/test';

/**
 * Stand in for Tauri's IPC so the real UI code runs in a plain browser: `ping` answers like the
 * feature crates do. Call it before `page.goto`.
 */
export async function mockTauri(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const w = window as unknown as { __TAURI_INTERNALS__: unknown };
    w.__TAURI_INTERNALS__ = {
      invoke: async (cmd: string, args: { feature?: string; command?: string }) => {
        if (cmd === 'call_feature' && args.command === 'ping') return { feature: args.feature, pong: true };
        throw new Error(`unmocked command ${cmd}`);
      },
    };
  });
}
