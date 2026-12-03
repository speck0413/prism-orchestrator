// PRISM design tokens (design spec section A). Plain data, no React or MUI, so tests can import it.
// Components read these through `theme.prism`, `theme.palette` or the `--prism-*` CSS variables
// (see `prismCssVariables`), never as literals.

export type ResolvedThemeMode = 'light' | 'dark';

export const STATUS_NAMES = ['needsYou', 'waiting', 'usage', 'ok', 'error', 'running'] as const;
export type StatusName = (typeof STATUS_NAMES)[number];

export interface StatusColors {
  /** Text and icon on any surface. */
  fg: string;
  /** Tinted fill. */
  bg: string;
  border: string;
  /** Bar, strong button, left edge. */
  solid: string;
  /** Text on `solid`. */
  onSolid: string;
}

export interface PrismTokens {
  surface: { app: string; paper: string; raised: string; sunken: string };
  action: { hover: string; selected: string };
  text: { primary: string; secondary: string; disabled: string };
  border: { hairline: string; strong: string };
  primary: { main: string; hover: string; contrastText: string };
  accent: { fg: string; soft: string };
  status: Record<StatusName, StatusColors>;
  scrim: string;
  elevation: { 0: string; 1: string; 2: string; 3: string };
  radius: { control: number; card: number; panel: number; dialog: number; pill: number };
  motion: { fast: number; standard: number; slow: number; easing: string };
  font: { family: string; mono: string };
  /** Spacing steps in px, indexed by the multiplier of `theme.spacing()`. */
  space: { 1: 4; 2: 8; 3: 12; 4: 16; 6: 24; 8: 32 };
  control: { compact: number; default: number; primary: number };
}

const FONT_FAMILY =
  '"Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, Roboto, "Helvetica Neue", sans-serif';
const FONT_MONO = '"Cascadia Mono", Consolas, ui-monospace, Menlo, monospace';

const shared = {
  radius: { control: 4, card: 6, panel: 10, dialog: 12, pill: 999 },
  motion: { fast: 120, standard: 200, slow: 320, easing: 'cubic-bezier(.2, 0, 0, 1)' },
  font: { family: FONT_FAMILY, mono: FONT_MONO },
  space: { 1: 4, 2: 8, 3: 12, 4: 16, 6: 24, 8: 32 },
  control: { compact: 28, default: 32, primary: 36 },
} as const;

export const PRISM_TOKENS: Record<ResolvedThemeMode, PrismTokens> = {
  light: {
    surface: { app: '#F3F4F7', paper: '#FFFFFF', raised: '#FFFFFF', sunken: '#ECEEF2' },
    action: { hover: '#E9ECF2', selected: '#DCE6FB' },
    text: { primary: '#1B1F27', secondary: '#586172', disabled: '#8D95A3' },
    border: { hairline: '#E1E4EA', strong: '#C5CAD3' },
    primary: { main: '#2458D3', hover: '#1D49B3', contrastText: '#FFFFFF' },
    accent: { fg: '#1D49B3', soft: '#E4ECFC' },
    status: {
      needsYou: { fg: '#8A4B00', bg: '#FFF1D6', border: '#E9B44C', solid: '#B45309', onSolid: '#FFFFFF' },
      waiting: { fg: '#4A5362', bg: '#ECEEF2', border: '#C5CAD3', solid: '#586172', onSolid: '#FFFFFF' },
      usage: { fg: '#6B35C2', bg: '#F1E9FD', border: '#C9B1F2', solid: '#6B35C2', onSolid: '#FFFFFF' },
      ok: { fg: '#17693F', bg: '#E1F4E9', border: '#9AD3B3', solid: '#1A7F4B', onSolid: '#FFFFFF' },
      error: { fg: '#B3261E', bg: '#FDE7E4', border: '#F0A8A0', solid: '#B3261E', onSolid: '#FFFFFF' },
      running: { fg: '#1D49B3', bg: '#E4ECFC', border: '#A9C0F3', solid: '#2458D3', onSolid: '#FFFFFF' },
    },
    scrim: 'rgba(20, 24, 33, 0.42)',
    elevation: {
      0: 'none',
      1: '0 1px 2px rgba(20, 24, 33, 0.08)',
      2: '0 4px 14px rgba(20, 24, 33, 0.14)',
      3: '0 16px 48px rgba(20, 24, 33, 0.24)',
    },
    ...shared,
  },
  dark: {
    surface: { app: '#14161A', paper: '#1C1F25', raised: '#23272F', sunken: '#171A1F' },
    action: { hover: '#2A2F39', selected: '#26365C' },
    text: { primary: '#E6E9EF', secondary: '#A3ACBA', disabled: '#6B7482' },
    border: { hairline: '#2E333D', strong: '#434A57' },
    primary: { main: '#3564DB', hover: '#4674EA', contrastText: '#FFFFFF' },
    accent: { fg: '#8FB0FF', soft: '#1B2747' },
    status: {
      needsYou: { fg: '#FFC66B', bg: '#3A2A0C', border: '#7A5718', solid: '#F2A93B', onSolid: '#1B1300' },
      waiting: { fg: '#B4BCC9', bg: '#262A32', border: '#434A57', solid: '#8791A1', onSolid: '#14161A' },
      usage: { fg: '#C9AEFF', bg: '#2B2142', border: '#5B4691', solid: '#A583F5', onSolid: '#160B33' },
      ok: { fg: '#6FD9A4', bg: '#12301F', border: '#256B45', solid: '#3BB67A', onSolid: '#05210F' },
      error: { fg: '#FF9A8D', bg: '#3B1714', border: '#8A3129', solid: '#E5594B', onSolid: '#1F0503' },
      running: { fg: '#8FB0FF', bg: '#1B2747', border: '#34509A', solid: '#3564DB', onSolid: '#FFFFFF' },
    },
    scrim: 'rgba(0, 0, 0, 0.6)',
    elevation: {
      0: 'none',
      1: '0 1px 2px rgba(0, 0, 0, 0.4)',
      2: '0 6px 18px rgba(0, 0, 0, 0.5)',
      3: '0 18px 56px rgba(0, 0, 0, 0.65)',
    },
    ...shared,
  },
};

const kebab = (s: string) => s.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);

/** `var(--prism-status-ok-fg)` style references for code that cannot reach the theme object
 *  (module-level maps, inline `style`, string borders). The variables are defined per theme. */
export const STATUS_VAR: Record<StatusName, StatusColors> = Object.fromEntries(
  STATUS_NAMES.map((name) => [
    name,
    Object.fromEntries(
      (['fg', 'bg', 'border', 'solid', 'onSolid'] as const).map((role) => [
        role,
        `var(--prism-status-${kebab(name)}-${kebab(role)})`,
      ]),
    ),
  ]),
) as unknown as Record<StatusName, StatusColors>;

export const TEXT_DISABLED_VAR = 'var(--prism-text-disabled)';

/** CSS custom properties for one theme, written onto `:root` by the theme's CssBaseline. */
export function prismCssVariables(t: PrismTokens): Record<string, string> {
  const vars: Record<string, string> = {
    '--prism-text-disabled': t.text.disabled,
    '--prism-accent-fg': t.accent.fg,
    '--prism-scrim': t.scrim,
    '--facet-focus-ring': t.accent.fg,
  };
  for (const name of STATUS_NAMES) {
    for (const [role, value] of Object.entries(t.status[name])) {
      vars[`--prism-status-${kebab(name)}-${kebab(role)}`] = value;
    }
  }
  return vars;
}
