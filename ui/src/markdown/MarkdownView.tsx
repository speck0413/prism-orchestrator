// The component the rest of the app uses. The renderer (markdown-it, DOMPurify, the highlighter, and through it
// Mermaid) is a separate lazy chunk, so it is fetched only when formatted text is first shown. Until then the
// text itself is shown, unformatted.
import React from 'react';
import type { MarkdownProps } from './Markdown';

const Renderer = React.lazy(() => import('./Markdown'));

export type { MarkdownProps } from './Markdown';

export const MarkdownView: React.FC<MarkdownProps> = (props) => (
  <React.Suspense
    fallback={
      <div data-testid={props.testId ?? 'markdown'} data-loading="true" style={{ whiteSpace: 'pre-wrap' }}>
        {props.source}
      </div>
    }
  >
    <Renderer {...props} />
  </React.Suspense>
);
