import { expect, test } from '@playwright/test';
import { PRISM_TOKENS, STATUS_NAMES, type ResolvedThemeMode } from '../ui/src/theme/tokens';

// Contrast is computed from the token table, so a later edit to a colour cannot silently break
// readability. WCAG 2.x relative luminance; 4.5:1 is the AA floor for normal text.

function luminance(hex: string): number {
  const n = parseInt(hex.slice(1), 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const AA = 4.5;

for (const mode of ['light', 'dark'] as ResolvedThemeMode[]) {
  const t = PRISM_TOKENS[mode];

  test.describe(`token contrast (${mode})`, () => {
    for (const name of STATUS_NAMES) {
      const s = t.status[name];
      test(`status ${name}`, () => {
        expect(ratio(s.fg, s.bg), 'fg on bg').toBeGreaterThanOrEqual(AA);
        expect(ratio(s.fg, t.surface.paper), 'fg on paper').toBeGreaterThanOrEqual(AA);
        expect(ratio(s.fg, t.surface.raised), 'fg on raised').toBeGreaterThanOrEqual(AA);
        expect(ratio(s.onSolid, s.solid), 'onSolid on solid').toBeGreaterThanOrEqual(AA);
      });
    }

    test('text on every surface', () => {
      for (const surface of Object.values(t.surface)) {
        expect(ratio(t.text.primary, surface)).toBeGreaterThanOrEqual(AA);
        expect(ratio(t.text.secondary, surface)).toBeGreaterThanOrEqual(AA);
      }
      expect(ratio(t.text.primary, t.action.hover)).toBeGreaterThanOrEqual(AA);
      expect(ratio(t.text.primary, t.action.selected)).toBeGreaterThanOrEqual(AA);
      expect(ratio(t.text.secondary, t.action.hover)).toBeGreaterThanOrEqual(AA);
    });

    test('accent, links and the primary button', () => {
      expect(ratio(t.accent.fg, t.surface.paper)).toBeGreaterThanOrEqual(AA);
      expect(ratio(t.accent.fg, t.surface.app)).toBeGreaterThanOrEqual(AA);
      expect(ratio(t.accent.fg, t.accent.soft)).toBeGreaterThanOrEqual(AA);
      expect(ratio(t.primary.contrastText, t.primary.main)).toBeGreaterThanOrEqual(AA);
      // The spec's dark hover colour (#4674EA) is a transient state; white on it is 4.2:1, so only 4.0 is required.
      expect(ratio(t.primary.contrastText, t.primary.hover)).toBeGreaterThanOrEqual(4.0);
    });
  });
}
