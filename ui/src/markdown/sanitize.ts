// The one place formatted-text HTML is cleaned. Everything the renderer produces passes through here,
// with a strict allow-list: no scripts, styles, frames, forms, pictures or inline event handlers.
import createDOMPurify from 'dompurify';

const purify = createDOMPurify(window);

const ALLOWED_TAGS = [
  'p', 'br', 'hr', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6',
  'strong', 'em', 'del', 's', 'code', 'pre', 'a', 'span', 'div', 'blockquote',
  'ul', 'ol', 'li', 'input', 'details', 'summary',
  'table', 'thead', 'tbody', 'tr', 'th', 'td',
];

const ALLOWED_ATTR = [
  'href', 'class', 'title', 'role', 'tabindex', 'start', 'open', 'type', 'checked', 'disabled',
  'colspan', 'rowspan', 'data-lang', 'data-md-kind', 'data-md-path', 'data-md-fragment',
];

purify.addHook('afterSanitizeAttributes', (node) => {
  if (node.nodeName === 'INPUT') {
    // The only input a document may hold is a read-only task box.
    node.setAttribute('type', 'checkbox');
    node.setAttribute('disabled', '');
  }
  if (node.nodeName === 'A') {
    node.setAttribute('rel', 'noopener noreferrer');
    node.removeAttribute('target');
  }
});

/** Sanitise an HTML string produced by the renderer. Returns a string that is safe to insert. */
export function sanitizeHtml(html: string): string {
  return purify.sanitize(html, {
    ALLOWED_TAGS,
    ALLOWED_ATTR: [...ALLOWED_ATTR, 'rel'],
    ALLOW_DATA_ATTR: false,
    // Attribute values are otherwise checked against the address pattern below, which only suits href.
    ADD_URI_SAFE_ATTR: ['data-md-kind', 'data-md-path', 'data-md-fragment', 'data-lang', 'tabindex', 'start', 'colspan', 'rowspan', 'type', 'open', 'disabled', 'checked', 'rel'],
    ALLOW_ARIA_ATTR: true,
    ALLOW_UNKNOWN_PROTOCOLS: false,
    ALLOWED_URI_REGEXP: /^(?:https?:|mailto:|#)/i,
    FORBID_TAGS: ['script', 'style', 'iframe', 'object', 'embed', 'img', 'svg', 'math', 'form', 'link', 'meta', 'base'],
    FORBID_ATTR: ['style', 'srcset', 'src', 'formaction', 'action'],
    RETURN_TRUSTED_TYPE: false,
  }) as string;
}

/** Sanitise a diagram drawing. Mermaid sanitises its own output too; this is the second, independent pass. */
export function sanitizeSvg(svg: string): string {
  return purify.sanitize(svg, {
    USE_PROFILES: { svg: true, svgFilters: true },
    ADD_TAGS: ['foreignObject'],
    ADD_ATTR: ['dominant-baseline'],
    HTML_INTEGRATION_POINTS: { foreignobject: true },
    FORBID_TAGS: ['script', 'iframe', 'object', 'embed', 'image', 'a'],
    FORBID_ATTR: ['href', 'xlink:href', 'src', 'onclick'],
    RETURN_TRUSTED_TYPE: false,
  }) as string;
}
