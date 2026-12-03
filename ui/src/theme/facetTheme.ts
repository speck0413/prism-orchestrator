import { createTheme, type Theme } from '@mui/material/styles';
import type { ThemeMode } from '../types/prism';
import { PRISM_TOKENS, prismCssVariables, type PrismTokens, type ResolvedThemeMode } from './tokens';

export { PRISM_TOKENS, STATUS_VAR, TEXT_DISABLED_VAR } from './tokens';
export type { PrismTokens, ResolvedThemeMode, StatusName } from './tokens';

declare module '@mui/material/styles' {
  interface Theme {
    prism: PrismTokens & { mono: { fontFamily: string; fontSize: string; lineHeight: string } };
  }
  interface ThemeOptions {
    prism?: PrismTokens & { mono: { fontFamily: string; fontSize: string; lineHeight: string } };
  }
}

/** Compatibility alias: the flat token set components were written against. Derived from the
 *  PRISM tokens; removed in batch 12 once nothing reads it. */
export interface FacetTokens {
  contentBg: string;
  panelBg: string;
  activityBarBg: string;
  statusBarBg: string;
  statusBarFg: string;
  textPrimary: string;
  textMuted: string;
  border: string;
  selectionBg: string;
  selectionFg: string;
  hoverBg: string;
  accent: string;
  focusRing: string;
  cardBg: string;
  chipBg: string;
  impactedCellBg: string;
  impactedCellBorder: string;
  /** Input, select and text-area background. */
  inputBg: string;
  /** Dialog title bar. */
  titleBarBg: string;
  /** Readable error text on the panel colour. */
  errorText: string;
}

function facetTokensFrom(t: PrismTokens): FacetTokens {
  return {
    contentBg: t.surface.app,
    panelBg: t.surface.paper,
    activityBarBg: t.surface.paper,
    statusBarBg: t.primary.main,
    statusBarFg: t.primary.contrastText,
    textPrimary: t.text.primary,
    textMuted: t.text.secondary,
    border: t.border.hairline,
    selectionBg: t.action.selected,
    selectionFg: t.text.primary,
    hoverBg: t.action.hover,
    accent: t.primary.main,
    focusRing: t.accent.fg,
    cardBg: t.surface.raised,
    chipBg: t.surface.sunken,
    impactedCellBg: t.action.selected,
    impactedCellBorder: t.accent.fg,
    inputBg: t.surface.sunken,
    titleBarBg: t.surface.paper,
    errorText: t.status.error.fg,
  };
}

export const FACET_TOKENS: Record<ResolvedThemeMode, FacetTokens> = {
  light: facetTokensFrom(PRISM_TOKENS.light),
  dark: facetTokensFrom(PRISM_TOKENS.dark),
};

/** The stored mode `system` follows the operating system; `dark+` is the old name of `dark`. */
export function resolveThemeMode(mode: ThemeMode | 'dark+', prefersDark: boolean): ResolvedThemeMode {
  if (mode === 'system') return prefersDark ? 'dark' : 'light';
  return mode === 'light' ? 'light' : 'dark';
}

function systemPrefersDark(): boolean {
  return typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-color-scheme: dark)').matches;
}

export function createFacetTheme(mode: ThemeMode): Theme {
  const resolved = resolveThemeMode(mode, systemPrefersDark());
  const t = PRISM_TOKENS[resolved];
  const isDark = resolved === 'dark';
  const { status } = t;
  const ring = `2px solid ${t.accent.fg}`;
  const ctl = t.control;

  const shadows = createTheme().shadows.slice() as unknown as Theme['shadows'];
  shadows[1] = t.elevation[1];
  shadows[2] = t.elevation[2];
  shadows[3] = t.elevation[3];

  const input = {
    minHeight: ctl.default,
    backgroundColor: t.surface.sunken,
    color: t.text.primary,
    '& .MuiOutlinedInput-notchedOutline': { borderColor: t.border.strong },
    '&:hover .MuiOutlinedInput-notchedOutline': { borderColor: t.text.secondary },
    '&.Mui-focused .MuiOutlinedInput-notchedOutline': { borderColor: t.accent.fg, borderWidth: 1 },
    '&.Mui-focused': { boxShadow: `0 0 0 1px ${t.accent.fg}` },
  };

  return createTheme({
    spacing: 4,
    palette: {
      mode: resolved,
      primary: { main: t.primary.main, dark: t.primary.hover, contrastText: t.primary.contrastText },
      success: { main: status.ok.solid, contrastText: status.ok.onSolid },
      warning: { main: status.needsYou.solid, contrastText: status.needsYou.onSolid },
      error: { main: status.error.solid, contrastText: status.error.onSolid },
      info: { main: status.running.solid, contrastText: status.running.onSolid },
      background: { default: t.surface.app, paper: t.surface.paper },
      text: { primary: t.text.primary, secondary: t.text.secondary, disabled: t.text.disabled },
      divider: t.border.hairline,
      action: { hover: t.action.hover, selected: t.action.selected },
    },
    typography: {
      fontFamily: t.font.family,
      htmlFontSize: 16,
      fontSize: 14,
      h1: { fontSize: '24px', lineHeight: '32px', fontWeight: 600 },
      h2: { fontSize: '20px', lineHeight: '28px', fontWeight: 600 },
      h3: { fontSize: '16px', lineHeight: '22px', fontWeight: 600 },
      subtitle1: { fontSize: '14px', lineHeight: '20px', fontWeight: 600 },
      subtitle2: { fontSize: '13px', lineHeight: '18px', fontWeight: 600 },
      body1: { fontSize: '14px', lineHeight: '20px', fontWeight: 400 },
      body2: { fontSize: '13px', lineHeight: '18px', fontWeight: 400 },
      caption: { fontSize: '12px', lineHeight: '16px', fontWeight: 400 },
      button: { fontSize: '13px', lineHeight: '18px', fontWeight: 600, textTransform: 'none' },
    },
    shape: { borderRadius: t.radius.control },
    shadows,
    transitions: {
      duration: { shortest: t.motion.fast, shorter: t.motion.fast, short: t.motion.standard, standard: t.motion.standard, complex: t.motion.slow },
      easing: { easeInOut: t.motion.easing, easeOut: t.motion.easing, easeIn: t.motion.easing, sharp: t.motion.easing },
    },
    prism: {
      ...t,
      mono: { fontFamily: t.font.mono, fontSize: '12px', lineHeight: '16px' },
    },
    components: {
      MuiCssBaseline: {
        styleOverrides: {
          ':root': prismCssVariables(t),
          body: { fontVariantNumeric: 'normal' },
          ':focus-visible': { outline: ring, outlineOffset: '1px' },
          '@media (prefers-reduced-motion: reduce)': {
            '*, *::before, *::after': { animationDuration: '0.01ms !important', animationIterationCount: '1 !important' },
          },
        },
      },
      // No elevation overlay: every Paper is a flat token colour in both themes.
      MuiPaper: { styleOverrides: { root: { backgroundImage: 'none' } } },
      MuiDialog: {
        styleOverrides: {
          paper: {
            backgroundImage: 'none',
            backgroundColor: t.surface.paper,
            color: t.text.primary,
            border: `1px solid ${t.border.hairline}`,
            borderRadius: t.radius.dialog,
            boxShadow: t.elevation[3],
          },
        },
      },
      MuiBackdrop: { styleOverrides: { root: { backgroundColor: t.scrim } } },
      MuiDialogTitle: {
        styleOverrides: {
          root: {
            color: t.text.primary,
            borderBottom: `1px solid ${t.border.hairline}`,
            padding: '16px 24px',
            fontSize: '20px',
            fontWeight: 600,
            lineHeight: '28px',
            flexShrink: 0,
          },
        },
      },
      MuiDialogContent: {
        styleOverrides: {
          root: {
            padding: '16px 24px',
            // MUI removes the top padding after a title; keep the spacing consistent instead.
            '.MuiDialogTitle-root + &': { paddingTop: 16 },
          },
        },
      },
      MuiDialogActions: {
        styleOverrides: {
          root: { padding: '12px 24px', borderTop: `1px solid ${t.border.hairline}`, flexShrink: 0 },
        },
      },
      MuiPopover: {
        styleOverrides: {
          paper: {
            backgroundImage: 'none',
            backgroundColor: t.surface.raised,
            color: t.text.primary,
            border: `1px solid ${t.border.hairline}`,
            borderRadius: t.radius.panel,
            boxShadow: t.elevation[2],
          },
        },
      },
      MuiMenu: {
        styleOverrides: {
          paper: {
            backgroundImage: 'none',
            backgroundColor: t.surface.raised,
            color: t.text.primary,
            border: `1px solid ${t.border.hairline}`,
            borderRadius: t.radius.panel,
            boxShadow: t.elevation[2],
          },
          list: { padding: 6 },
        },
      },
      MuiMenuItem: {
        styleOverrides: {
          root: {
            minHeight: ctl.default,
            borderRadius: t.radius.control,
            fontSize: '13px',
            '&:hover': { backgroundColor: t.action.hover },
            '&.Mui-selected, &.Mui-selected:hover': { backgroundColor: t.action.selected, color: t.text.primary },
          },
        },
      },
      MuiOutlinedInput: {
        styleOverrides: {
          root: input,
          input: { '&::placeholder': { color: t.text.secondary, opacity: 1 } },
        },
      },
      MuiSelect: { styleOverrides: { select: { minHeight: 'auto' } } },
      MuiInputLabel: {
        styleOverrides: { root: { color: t.text.secondary, '&.Mui-focused': { color: t.accent.fg } } },
      },
      MuiFormHelperText: { styleOverrides: { root: { color: t.text.secondary, fontSize: '12px', lineHeight: '16px' } } },
      MuiButtonBase: {
        defaultProps: { disableRipple: true },
        styleOverrides: { root: { '&:focus-visible': { outline: ring, outlineOffset: '1px' } } },
      },
      MuiButton: {
        defaultProps: { disableElevation: true },
        styleOverrides: {
          root: { textTransform: 'none', fontWeight: 600, borderRadius: t.radius.control },
          sizeSmall: { minHeight: ctl.compact, padding: '2px 10px', fontSize: '13px' },
          sizeMedium: { minHeight: ctl.default, padding: '4px 12px', fontSize: '13px' },
          sizeLarge: { minHeight: ctl.primary, padding: '6px 16px', fontSize: '13px' },
          containedPrimary: { '&:hover': { backgroundColor: t.primary.hover } },
          outlined: { borderColor: t.border.strong },
          // The accent blue is too dim for text on panels; use the AA-safe accent foreground.
          textPrimary: { color: t.accent.fg },
          outlinedPrimary: { color: t.accent.fg },
        },
      },
      MuiLink: { styleOverrides: { root: { color: t.accent.fg } } },
      MuiIconButton: { styleOverrides: { root: { borderRadius: t.radius.control } } },
      MuiChip: {
        styleOverrides: {
          root: { height: 22, borderRadius: t.radius.pill, fontSize: '12px' },
          label: { paddingLeft: 8, paddingRight: 8 },
        },
      },
      MuiTooltip: {
        defaultProps: { enterDelay: 400 },
        styleOverrides: {
          tooltip: {
            fontSize: '12px',
            lineHeight: '16px',
            backgroundColor: isDark ? t.surface.raised : t.text.primary,
            color: isDark ? t.text.primary : t.surface.paper,
            border: `1px solid ${isDark ? t.border.strong : t.text.primary}`,
          },
        },
      },
      MuiTabs: { styleOverrides: { root: { minHeight: 40 }, indicator: { height: 2, backgroundColor: t.accent.fg } } },
      MuiTab: {
        styleOverrides: {
          root: {
            minHeight: 40,
            textTransform: 'none',
            fontSize: '13px',
            fontWeight: 600,
            color: t.text.secondary,
            '&.Mui-selected': { color: t.accent.fg },
          },
        },
      },
      MuiRadio: { defaultProps: { color: 'primary' }, styleOverrides: { root: { color: t.border.strong } } },
      MuiCheckbox: { defaultProps: { color: 'primary' }, styleOverrides: { root: { color: t.border.strong } } },
      MuiSwitch: { defaultProps: { color: 'primary' } },
      MuiAlert: {
        styleOverrides: {
          root: { borderRadius: t.radius.card, fontSize: '13px' },
          standardSuccess: { backgroundColor: status.ok.bg, color: status.ok.fg, border: `1px solid ${status.ok.border}` },
          standardWarning: { backgroundColor: status.needsYou.bg, color: status.needsYou.fg, border: `1px solid ${status.needsYou.border}` },
          standardError: { backgroundColor: status.error.bg, color: status.error.fg, border: `1px solid ${status.error.border}` },
          standardInfo: { backgroundColor: status.running.bg, color: status.running.fg, border: `1px solid ${status.running.border}` },
        },
      },
      MuiLinearProgress: {
        styleOverrides: { root: { height: 6, borderRadius: 3, backgroundColor: t.surface.sunken } },
      },
      MuiTableCell: {
        styleOverrides: {
          root: { fontSize: '13px', padding: '8px 10px', borderColor: t.border.hairline },
          head: { fontSize: '12px', fontWeight: 600, color: t.text.secondary },
        },
      },
    },
  });
}
