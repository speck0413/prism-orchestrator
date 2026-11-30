import { createTheme, type Theme } from '@mui/material/styles';
import type { ThemeMode } from '../types/prism';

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
  /** Input, select and text-area background (VS Code input colour). */
  inputBg: string;
  /** Dialog title bar: slightly distinct from the panel surface. */
  titleBarBg: string;
  /** Readable error text on the panel colour. */
  errorText: string;
}

export const FACET_TOKENS: Record<ThemeMode, FacetTokens> = {
  'dark+': {
    contentBg: '#1e1e1e',
    panelBg: '#252526',
    activityBarBg: '#333333',
    statusBarBg: '#007acc',
    statusBarFg: '#ffffff',
    textPrimary: '#cccccc',
    textMuted: '#9d9d9d',
    border: '#3c3c3c',
    selectionBg: '#264f78',
    selectionFg: '#ffffff',
    hoverBg: '#2a2d2e',
    accent: '#007acc',
    focusRing: '#3794ff',
    cardBg: '#252526',
    chipBg: '#2d2d30',
    impactedCellBg: '#1f4e79',
    impactedCellBorder: '#3794ff',
    inputBg: '#313131',
    titleBarBg: '#2d2d30',
    errorText: '#f48771',
  },
  light: {
    contentBg: '#ffffff',
    panelBg: '#f3f3f3',
    activityBarBg: '#e8e8e8',
    statusBarBg: '#007acc',
    statusBarFg: '#ffffff',
    textPrimary: '#1f1f1f',
    textMuted: '#595959',
    border: '#d4d4d4',
    selectionBg: '#cce5ff',
    selectionFg: '#1f1f1f',
    hoverBg: '#e8e8e8',
    accent: '#007acc',
    focusRing: '#005a9e',
    cardBg: '#fafafa',
    chipBg: '#e6e6e6',
    impactedCellBg: '#d0e8ff',
    impactedCellBorder: '#007acc',
    inputBg: '#ffffff',
    titleBarBg: '#e5e5e5',
    errorText: '#a1260d',
  },
};

export function createFacetTheme(mode: ThemeMode): Theme {
  const tokens = FACET_TOKENS[mode];
  const isDark = mode === 'dark+';

  return createTheme({
    spacing: 4,
    palette: {
      mode: isDark ? 'dark' : 'light',
      primary: {
        main: tokens.accent,
        contrastText: '#ffffff',
      },
      background: {
        default: tokens.contentBg,
        paper: tokens.panelBg,
      },
      text: {
        primary: tokens.textPrimary,
        secondary: tokens.textMuted,
      },
      divider: tokens.border,
    },
    typography: {
      fontFamily:
        '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, sans-serif',
      fontSize: 13,
      button: {
        textTransform: 'none',
        fontSize: '13px',
        fontWeight: 500,
      },
      body1: {
        fontSize: '13px',
      },
      body2: {
        fontSize: '13px',
      },
      caption: {
        fontSize: '12px',
      },
    },
    shape: {
      borderRadius: 3,
    },
    components: {
      // No elevation overlay: every Paper (dialogs, menus, popovers) is the panel colour in both themes.
      MuiPaper: {
        styleOverrides: {
          root: {
            backgroundImage: 'none',
          },
        },
      },
      MuiDialog: {
        styleOverrides: {
          paper: {
            backgroundImage: 'none',
            backgroundColor: tokens.panelBg,
            color: tokens.textPrimary,
            border: `1px solid ${tokens.border}`,
            borderRadius: 4,
            boxShadow: isDark ? '0 8px 32px rgba(0,0,0,0.6)' : '0 8px 32px rgba(0,0,0,0.22)',
          },
        },
      },
      MuiDialogTitle: {
        styleOverrides: {
          root: {
            backgroundColor: tokens.titleBarBg,
            color: tokens.textPrimary,
            borderBottom: `1px solid ${tokens.border}`,
            padding: '10px 24px',
            fontSize: '14px',
            fontWeight: 700,
            lineHeight: 1.4,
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
          root: {
            padding: '10px 24px',
            borderTop: `1px solid ${tokens.border}`,
            flexShrink: 0,
          },
        },
      },
      MuiPopover: {
        styleOverrides: {
          paper: {
            backgroundImage: 'none',
            backgroundColor: tokens.panelBg,
            color: tokens.textPrimary,
            border: `1px solid ${tokens.border}`,
          },
        },
      },
      MuiMenu: {
        styleOverrides: {
          paper: {
            backgroundImage: 'none',
            backgroundColor: tokens.panelBg,
            color: tokens.textPrimary,
            border: `1px solid ${tokens.border}`,
          },
        },
      },
      MuiMenuItem: {
        styleOverrides: {
          root: {
            '&:hover': { backgroundColor: tokens.hoverBg },
            '&.Mui-selected, &.Mui-selected:hover': {
              backgroundColor: tokens.selectionBg,
              color: tokens.selectionFg,
            },
          },
        },
      },
      MuiOutlinedInput: {
        styleOverrides: {
          root: {
            backgroundColor: tokens.inputBg,
            color: tokens.textPrimary,
            '& .MuiOutlinedInput-notchedOutline': { borderColor: tokens.border },
            '&:hover .MuiOutlinedInput-notchedOutline': { borderColor: tokens.textMuted },
            '&.Mui-focused .MuiOutlinedInput-notchedOutline': {
              borderColor: tokens.focusRing,
              borderWidth: 1,
            },
            '&.Mui-focused': { boxShadow: `0 0 0 1px ${tokens.focusRing}` },
          },
          input: {
            '&::placeholder': { color: tokens.textMuted, opacity: 1 },
          },
        },
      },
      MuiInputLabel: {
        styleOverrides: {
          root: { color: tokens.textMuted, '&.Mui-focused': { color: tokens.focusRing } },
        },
      },
      MuiFormHelperText: {
        styleOverrides: { root: { color: tokens.textMuted } },
      },
      MuiButtonBase: {
        defaultProps: {
          disableRipple: true,
        },
        styleOverrides: {
          root: {
            '&:focus-visible': {
              outline: `2px solid ${tokens.focusRing}`,
              outlineOffset: '-1px',
            },
          },
        },
      },
      MuiButton: {
        styleOverrides: {
          root: {
            minHeight: 28,
            padding: '4px 10px',
            fontSize: '13px',
            textTransform: 'none',
          },
          // The accent blue is too dim for text on panels; use the AA-safe focus blue for text buttons.
          textPrimary: { color: tokens.focusRing },
          outlinedPrimary: { color: tokens.focusRing },
        },
      },
      MuiLink: {
        styleOverrides: { root: { color: tokens.focusRing } },
      },
      MuiIconButton: {
        styleOverrides: {
          root: {
            borderRadius: 3,
          },
        },
      },
      MuiTooltip: {
        styleOverrides: {
          tooltip: {
            fontSize: '12px',
            backgroundColor: isDark ? '#1b1b1c' : '#252526',
            color: '#f3f3f3',
            border: `1px solid ${tokens.border}`,
          },
        },
      },
    },
  });
}
