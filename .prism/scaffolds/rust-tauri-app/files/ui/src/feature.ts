{{#if design_kit}}import type { Command } from './shell/commands';
import type { IconName } from './shell/icons';

{{/if}}/** One capability of the app. Each lives in its own folder under `features/`. */
export interface Feature {
  /** Stable id, equal to the folder name; used in `data-testid` attributes and URLs. */
  id: string;
  title: string;
{{#if design_kit}}  /** The icon of its section in the bottom bar and the More sheet (see `IconName`). */
  icon?: IconName;
  /** Commands this feature adds to the shell (the command row, the palette, the More sheet). */
  commands?: Command[];
{{/if}}  /** Draw the feature into `el`. May return a function that undoes it. */
  mount(el: HTMLElement): void | (() => void);
}
