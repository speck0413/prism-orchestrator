// Shared layout and theme checks of the PRISM UI guide. A project's own spec files call these in
// a few lines (see e2e/layout.spec.ts and e2e/theme.spec.ts; this file lives at e2e/support/ui-checks.ts): `expect(await layoutProblems(page)).toEqual([])`,
// so a failure lists every finding at once, each starting with the rule it breaks.
import type { Page } from '@playwright/test';
import { PRISM_TOKENS, STATUS_NAMES, cssVariables, type ResolvedThemeMode } from '../../ui/src/theme/tokens';

/** The viewports of the checks (UI-21, UI-29, UI-30). */
export const SIZES = {
  wide: { width: 1280, height: 800 },
  phone: { width: 390, height: 844 },
  narrow: { width: 320, height: 568 },
} as const;

export interface LayoutFindings {
  /** Findings, each starting with the rule id; empty when the page is fine. */
  problems: string[];
  /** What the page showed, for the test's failure message. */
  facts: { scrollWidth: number; innerWidth: number; bottomBar: boolean; ribbon: boolean; touch: boolean };
}

/** Measure the current page (UI-02, UI-11, UI-29 to UI-33, UI-37, UI-70). */
export async function measureLayout(page: Page): Promise<LayoutFindings> {
  return page.evaluate(() => {
    const problems: string[] = [];
    const root = document.documentElement;
    const touch = matchMedia('(pointer: coarse)').matches;
    const phone = innerWidth < 600;
    const shown = (el: Element): boolean => {
      const box = el.getBoundingClientRect();
      const style = getComputedStyle(el);
      return box.width > 0 && box.height > 0 && style.visibility !== 'hidden' && style.display !== 'none';
    };
    const label = (el: Element): string => {
      const tag = el.tagName.toLowerCase();
      const id = el.getAttribute('data-testid') ?? el.getAttribute('data-cmd') ?? el.id;
      return id ? `${tag}[${id}]` : `${tag} "${(el.textContent ?? '').trim().slice(0, 24)}"`;
    };

    if (root.scrollWidth > innerWidth + 1) {
      problems.push(`UI-29: the page scrolls sideways (${root.scrollWidth} px of content in ${innerWidth} px)`);
    }

    const controls = [
      ...document.querySelectorAll('button, a[href], input:not([type="hidden"]), select, textarea, [role="tab"], [role="menuitem"]'),
    ].filter((el) => shown(el) && !el.closest('dialog:not([open])'));
    const minimum = touch ? 44 : 24;
    for (const el of controls) {
      const box = el.getBoundingClientRect();
      if (box.width < minimum - 0.5 || box.height < minimum - 0.5) {
        problems.push(
          `UI-33: ${label(el)} is ${Math.round(box.width)} x ${Math.round(box.height)} px, under ${minimum} x ${minimum}`,
        );
      }
      const name =
        el.getAttribute('aria-label') ||
        el.getAttribute('aria-labelledby') ||
        (el.textContent ?? '').trim() ||
        el.getAttribute('title') ||
        (el instanceof HTMLInputElement && el.labels?.length ? 'labelled' : '') ||
        el.getAttribute('placeholder');
      if (!name) problems.push(`UI-70: ${label(el)} has no accessible name`);
      if (phone && (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement)) {
        if (parseFloat(getComputedStyle(el).fontSize) < 16) {
          problems.push(`UI-37: ${label(el)} has text under 16 px on a phone`);
        }
      }
    }

    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const parent = node.parentElement;
      if (!parent || !(node.textContent ?? '').trim() || !shown(parent) || parent.closest('script, style')) continue;
      if (parent.closest('.p-sr-only') || parent.closest('dialog:not([open])')) continue;
      const size = parseFloat(getComputedStyle(parent).fontSize);
      if (size < 12) problems.push(`UI-11: ${label(parent)} has text at ${size} px, under 12`);
    }

    const bar = document.querySelector('.p-bottombar');
    const ribbon = document.querySelector('.p-ribbon');
    const bottomBar = !!bar && shown(bar);
    const ribbonShown = !!ribbon && shown(ribbon);
    if (phone) {
      if (ribbonShown) problems.push('UI-30: the command row is shown on a phone');
      if (bar && !bottomBar) problems.push('UI-31: the bottom bar is hidden on a phone');
      if (bar && bar.querySelectorAll('.p-bottombar-item').length > 5) {
        problems.push('UI-31: the bottom bar has more than 5 items');
      }
      const appbar = document.querySelector('.p-appbar');
      if (appbar && appbar.getBoundingClientRect().height > 48 + 64) {
        problems.push('UI-30: the top bar is taller than 48 px plus the safe area');
      }
    } else if (bottomBar) {
      problems.push('UI-30: the bottom bar is shown on a wide window');
    }
    const main = document.querySelector('.p-main');
    if (main && main.getBoundingClientRect().top > 200) {
      problems.push('UI-02: the bars above the main area take more than 200 px');
    }
    return {
      problems,
      facts: { scrollWidth: root.scrollWidth, innerWidth, bottomBar, ribbon: ribbonShown, touch },
    };
  });
}

function luminance(hex: string): number {
  const h = hex.replace('#', '');
  const full = h.length === 3 ? [...h].map((c) => c + c).join('') : h.slice(0, 6);
  const channel = (i: number) => {
    const v = parseInt(full.slice(i, i + 2), 16) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4);
}

/** WCAG contrast ratio of two #rrggbb colours. */
export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** Every text/background and accent pair of the tokens is at least 4.5:1 (UI-73). */
export function tokenContrastProblems(): string[] {
  const problems: string[] = [];
  const need = (what: string, fg: string, bg: string) => {
    const ratio = contrast(fg, bg);
    if (ratio < 4.5) problems.push(`UI-73: ${what} is ${ratio.toFixed(2)}:1, under 4.5:1`);
  };
  for (const mode of ['light', 'dark'] as const) {
    const t = PRISM_TOKENS[mode];
    for (const surface of ['app', 'paper', 'raised', 'sunken'] as const) {
      need(`${mode} primary text on ${surface}`, t.text.primary, t.surface[surface]);
      need(`${mode} secondary text on ${surface}`, t.text.secondary, t.surface[surface]);
      need(`${mode} accent text on ${surface}`, t.accent.fg, t.surface[surface]);
    }
    need(`${mode} accent text on its soft fill`, t.accent.fg, t.accent.soft);
    need(`${mode} text on the primary button`, t.primary.contrastText, t.primary.main);
    need(`${mode} text on the primary button, hovered`, t.primary.contrastText, t.primary.hover);
    for (const name of STATUS_NAMES) {
      const s = t.status[name];
      need(`${mode} ${name} text on its tint`, s.fg, s.bg);
      need(`${mode} ${name} text on paper`, s.fg, t.surface.paper);
      need(`${mode} ${name} text on its solid`, s.onSolid, s.solid);
    }
  }
  return problems;
}

/**
 * The colours the page really uses equal the TypeScript tokens in `mode` (UI-14): `tokens.css` and
 * `tokens.ts` are one palette. The page must be showing `mode` (use `colorScheme` or the theme button).
 */
export async function themeParityProblems(page: Page, mode: ResolvedThemeMode): Promise<string[]> {
  const computed = await page.evaluate(() => {
    const style = getComputedStyle(document.documentElement);
    return Object.fromEntries(
      [...new Set([...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]).flatMap((rule) =>
        rule instanceof CSSStyleRule ? [...rule.style].filter((n) => n.startsWith('--prism-')) : []))]
        .map((name) => [name, style.getPropertyValue(name).trim()]),
    );
  });
  const problems: string[] = [];
  for (const [name, value] of Object.entries(cssVariables(mode))) {
    if (!value.startsWith('#')) continue;
    const seen = (computed as Record<string, string>)[name];
    if (!seen || seen.toLowerCase() !== value.toLowerCase()) {
      problems.push(`UI-14: ${name} is ${seen ?? 'missing'} on the page in ${mode}, tokens.ts says ${value}`);
    }
  }
  return problems;
}

/** The findings of [`measureLayout`] alone. */
export async function layoutProblems(page: Page): Promise<string[]> {
  return (await measureLayout(page)).problems;
}
