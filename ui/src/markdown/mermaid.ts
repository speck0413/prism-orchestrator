// Diagram drawing. This module is only ever loaded through a dynamic import (see MermaidDiagram.tsx), and it
// loads Mermaid itself with another dynamic import, so neither is in the first-paint bundle.
// Colours come from the PRISM tokens for the current theme; a document cannot override them.
import { PRISM_TOKENS, type ResolvedThemeMode } from '../theme/tokens';
import { sanitizeSvg } from './sanitize';

export type DiagramResult = { svg: string } | { error: string; line?: number };

type MermaidApi = typeof import('mermaid').default;

let apiPromise: Promise<MermaidApi> | null = null;
let configuredFor: ResolvedThemeMode | null = null;
let counter = 0;
let queue: Promise<unknown> = Promise.resolve();
const cache = new Map<string, DiagramResult>();
const CACHE_LIMIT = 50;

function loadApi(): Promise<MermaidApi> {
  if (!apiPromise) {
    apiPromise = import('mermaid').then((m) => m.default);
    apiPromise.catch(() => {
      apiPromise = null; // let "Try again" load it afresh
    });
  }
  return apiPromise;
}

export function themeVariables(mode: ResolvedThemeMode): Record<string, string | boolean> {
  const t = PRISM_TOKENS[mode];
  const s = t.status;
  return {
    darkMode: mode === 'dark',
    fontFamily: t.font.family,
    fontSize: '13px',
    primaryColor: t.surface.raised,
    primaryTextColor: t.text.primary,
    primaryBorderColor: t.border.strong,
    secondaryColor: t.accent.soft,
    secondaryTextColor: t.text.primary,
    secondaryBorderColor: t.border.strong,
    tertiaryColor: t.surface.sunken,
    tertiaryTextColor: t.text.primary,
    tertiaryBorderColor: t.border.strong,
    lineColor: t.text.secondary,
    textColor: t.text.primary,
    mainBkg: t.surface.raised,
    nodeBorder: t.border.strong,
    edgeLabelBackground: t.surface.paper,
    clusterBkg: t.surface.sunken,
    clusterBorder: t.border.hairline,
    noteBkgColor: s.needsYou.bg,
    noteTextColor: s.needsYou.fg,
    noteBorderColor: s.needsYou.border,
    actorBkg: t.surface.raised,
    actorBorder: t.border.strong,
    actorTextColor: t.text.primary,
    signalColor: t.text.secondary,
    signalTextColor: t.text.primary,
    activationBkgColor: s.running.bg,
    activationBorderColor: s.running.border,
    taskBkgColor: s.running.bg,
    activeTaskBkgColor: s.running.solid,
    doneTaskBkgColor: s.ok.bg,
    critBkgColor: s.error.bg,
    todayLineColor: s.needsYou.solid,
    pie1: s.running.solid,
    pie2: s.ok.solid,
    pie3: s.needsYou.solid,
    pie4: s.usage.solid,
    pie5: s.error.solid,
    pie6: s.waiting.solid,
  };
}

async function configure(api: MermaidApi, mode: ResolvedThemeMode): Promise<void> {
  if (configuredFor === mode) return;
  api.initialize({
    startOnLoad: false,
    securityLevel: 'strict',
    theme: 'base',
    themeVariables: themeVariables(mode),
    fontFamily: PRISM_TOKENS[mode].font.family,
    // Mermaid 12 defaults to the ELK engine, which PRISM does not ship (see vite.config.ts); dagre draws everything.
    layout: 'dagre',
    state: { layout: 'dagre' },
    // Labels are drawn as SVG text, not embedded HTML, so the drawing can be sanitised as plain SVG.
    htmlLabels: false,
    flowchart: { htmlLabels: false },
    suppressErrorRendering: true,
    maxTextSize: 50_000,
    maxEdges: 500,
    // A document cannot restyle the app or loosen the security level with an %%{init}%% directive.
    secure: ['secure', 'securityLevel', 'startOnLoad', 'maxTextSize', 'maxEdges', 'theme', 'themeVariables', 'themeCSS', 'fontFamily', 'layout'],
  });
  configuredFor = mode;
}

function hash(s: string): string {
  let h = 5381;
  for (let i = 0; i < s.length; i++) h = ((h << 5) + h + s.charCodeAt(i)) | 0;
  return `${s.length}:${h}`;
}

function errorMessage(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === 'string') return e;
  if (e && typeof e === 'object' && 'str' in e) return String((e as { str: unknown }).str);
  return 'The diagram text could not be understood';
}

function drawOne(source: string, mode: ResolvedThemeMode): Promise<DiagramResult> {
  return loadApi().then(async (api) => {
    await configure(api, mode);
    const host = document.createElement('div');
    host.setAttribute('aria-hidden', 'true');
    host.style.cssText = 'position:fixed;left:-10000px;top:0;width:1200px;visibility:hidden;pointer-events:none';
    document.body.appendChild(host);
    try {
      const { svg } = await api.render(`prism-diagram-${++counter}`, source, host);
      return { svg: sanitizeSvg(svg) };
    } catch (e) {
      const message = errorMessage(e);
      const m = /line\s+(\d+)/i.exec(message);
      return { error: message, line: m ? Number(m[1]) : undefined };
    } finally {
      host.remove();
    }
  });
}

/** Draw a diagram. Calls are queued one at a time and cached by source and theme. Never throws for bad text;
 *  rejects only when Mermaid itself cannot be loaded. */
export function renderDiagram(source: string, mode: ResolvedThemeMode): Promise<DiagramResult> {
  const key = `${mode}|${hash(source)}`;
  const hit = cache.get(key);
  if (hit) return Promise.resolve(hit);
  const run = queue.then(() => drawOne(source, mode));
  queue = run.catch(() => undefined);
  return run.then((result) => {
    cache.set(key, result);
    if (cache.size > CACHE_LIMIT) cache.delete(cache.keys().next().value as string);
    return result;
  });
}
