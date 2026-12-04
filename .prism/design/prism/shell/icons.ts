// Inline SVG icons for the shell and the shared components (UI-42): one set, stroke="currentColor", so
// they follow the theme. 16 px in buttons, 22 px in the bottom bar (base.css sizes them).

const PATHS = {
  app: '<rect x="4" y="4" width="16" height="16" rx="3" />',
  open: '<path d="M3 7h6l2 2h10v10H3z" />',
  search: '<circle cx="11" cy="11" r="6" /><path d="m20 20-4.5-4.5" />',
  pages: '<rect x="5" y="3" width="11" height="15" rx="1" /><path d="M9 21h10V7" />',
  export: '<path d="M12 15V4m0 0-4 4m4-4 4 4M5 14v6h14v-6" />',
  import: '<path d="M12 4v11m0 0-4-4m4 4 4-4M5 14v6h14v-6" />',
  more: '<circle cx="5" cy="12" r="1" /><circle cx="12" cy="12" r="1" /><circle cx="19" cy="12" r="1" />',
  theme: '<path d="M20 14A8 8 0 1 1 10 4a6 6 0 0 0 10 10z" />',
  ok: '<path d="m5 12 5 5 9-10" />',
  alert: '<path d="M12 4 3 20h18zM12 10v5m0 2.5v.5" />',
  run: '<path d="M4 12a8 8 0 0 1 14-5m2-3v4h-4M20 12a8 8 0 0 1-14 5m-2 3v-4h4" />',
  add: '<path d="M12 5v14M5 12h14" />',
  close: '<path d="m6 6 12 12M18 6 6 18" />',
  back: '<path d="M15 5 8 12l7 7" />',
  forward: '<path d="m9 5 7 7-7 7" />',
  menu: '<path d="M4 7h16M4 12h16M4 17h16" />',
  settings: '<circle cx="12" cy="12" r="3" /><path d="M12 3v3m0 12v3M3 12h3m12 0h3M5.6 5.6l2.1 2.1m8.6 8.6 2.1 2.1m0-12.8-2.1 2.1m-8.6 8.6-2.1 2.1" />',
  home: '<path d="M4 11 12 4l8 7v9h-5v-6H9v6H4z" />',
  list: '<path d="M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01" />',
  grid: '<rect x="4" y="4" width="7" height="7" /><rect x="13" y="4" width="7" height="7" /><rect x="4" y="13" width="7" height="7" /><rect x="13" y="13" width="7" height="7" />',
  edit: '<path d="M4 20h4L19 9l-4-4L4 16z" />',
  delete: '<path d="M5 7h14M10 7V4h4v3m-7 0 1 13h8l1-13" />',
  save: '<path d="M5 4h11l3 3v13H5zM8 4v5h7V4M8 20v-6h8v6" />',
  view: '<path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z" /><circle cx="12" cy="12" r="3" />',
  info: '<circle cx="12" cy="12" r="9" /><path d="M12 11v6m0-9.5v.5" />',
  copy: '<rect x="8" y="8" width="12" height="12" rx="1" /><path d="M16 8V4H4v12h4" />',
  chart: '<path d="M4 20V4m0 16h16M8 16v-4m4 4V8m4 8v-6" />',
} as const;

export type IconName = keyof typeof PATHS;

const SVG_NS = 'http://www.w3.org/2000/svg';

/** An inline SVG icon. Decorative: the button or label next to it carries the name. */
export function icon(name: IconName | string, className = ''): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  if (className) svg.setAttribute('class', className);
  svg.innerHTML = PATHS[name as IconName] ?? PATHS.app;
  return svg;
}
