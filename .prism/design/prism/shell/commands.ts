// The command registry (UI-25). Every command is one entry in one list; the ribbon, the palette, the
// keyboard shortcuts, the phone bottom bar and the More sheet are all drawn from it. A feature adds
// commands from its own folder (`commands` on its `feature`); it never edits the shell.
import type { IconName } from './icons';

/** What a command may read when it decides whether it can run. */
export interface CommandContext {
  /** Id of the feature shown now. */
  feature: string;
  /** Show another feature. */
  show(id: string): void;
}

export interface Command {
  /** 'pages.rotate': also the `data-cmd` attribute of every control that draws it. */
  id: string;
  /** A verb in sentence case; ends with an ellipsis when it asks for more first. */
  label: string;
  icon: IconName;
  /** The ribbon tab and the heading of the More sheet. */
  tab: string;
  /** The named group inside the ribbon. */
  group: string;
  /** For example 'Ctrl+K'. Ctrl also answers to Cmd on a Mac. */
  shortcut?: string;
  /** What stays labelled as the window narrows. */
  priority: 'keep' | 'normal' | 'low' | 'overflow';
  /** The bottom bar (at most four per context) or the More sheet. */
  phone: 'bar' | 'sheet';
  /** The reason a command cannot work on a phone; rare, and listed in the specification. */
  wideOnly?: string;
  kind: 'button' | 'toggle' | 'menu';
  /** `true`, or the reason it cannot run now (shown as the tooltip of the disabled control). */
  enabled(ctx: CommandContext): true | string;
  pressed?(ctx: CommandContext): boolean;
  run(ctx: CommandContext): void | Promise<void>;
}

/** The fields a feature has to give; the rest has a default. */
export type CommandInput = Pick<Command, 'id' | 'label' | 'icon' | 'tab' | 'group' | 'run'> &
  Partial<Omit<Command, 'id' | 'label' | 'icon' | 'tab' | 'group' | 'run'>>;

export function defineCommand(input: CommandInput): Command {
  return {
    priority: 'normal',
    phone: 'sheet',
    kind: 'button',
    enabled: () => true,
    ...input,
  };
}

/** The part of a feature the shell reads. The scaffold's `Feature` has these fields. */
export interface ShellFeature {
  id: string;
  title: string;
  icon?: IconName;
  commands?: Command[];
  mount(el: HTMLElement): void | (() => void);
}

/** The tab that holds the generated "show this feature" commands. */
export const VIEW_TAB = 'View';

/** Every command: each feature's own, then one `view.<id>` per feature (UI-31, UI-32). */
export function collectCommands(features: ShellFeature[]): Command[] {
  const own = features.flatMap((feature) => feature.commands ?? []);
  const ids = new Set<string>();
  for (const command of own) {
    if (ids.has(command.id)) throw new Error(`Two commands share the id ${command.id}`);
    ids.add(command.id);
  }
  const views = features.map((feature) =>
    defineCommand({
      id: `view.${feature.id}`,
      label: feature.title,
      icon: feature.icon ?? 'app',
      tab: VIEW_TAB,
      group: 'Sections',
      phone: 'bar',
      kind: 'toggle',
      pressed: (ctx) => ctx.feature === feature.id,
      run: (ctx) => ctx.show(feature.id),
    }),
  );
  return [...own, ...views];
}

const isMac = () => typeof navigator !== 'undefined' && /mac/i.test(navigator.platform);

/** Whether a key press is `shortcut` ('Ctrl+K', 'Ctrl+Shift+E', 'Alt+1'). */
export function matchShortcut(event: KeyboardEvent, shortcut: string): boolean {
  const parts = shortcut.split('+').map((p) => p.trim().toLowerCase());
  const key = parts[parts.length - 1];
  const wants = new Set(parts.slice(0, -1));
  const primary = isMac() ? event.metaKey : event.ctrlKey;
  return (
    event.key.toLowerCase() === key &&
    wants.has('ctrl') === primary &&
    wants.has('shift') === event.shiftKey &&
    wants.has('alt') === event.altKey
  );
}

/** Run a command if it is enabled. Returns false when it is not. */
export function runCommand(command: Command, ctx: CommandContext): boolean {
  if (command.enabled(ctx) !== true) return false;
  void command.run(ctx);
  return true;
}
