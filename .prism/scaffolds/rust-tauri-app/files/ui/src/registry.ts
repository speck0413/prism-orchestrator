import type { Feature } from './feature';

// Every `features/<name>/index.ts` that exports `feature` is registered, so adding a capability
// never means editing the shell.
const modules = import.meta.glob<{ feature: Feature }>('./features/*/index.ts', { eager: true });

export const features: Feature[] = Object.values(modules)
  .map((m) => m.feature)
  .sort((a, b) => a.id.localeCompare(b.id));
