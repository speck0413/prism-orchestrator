// The component the rest of the app uses. The renderer (markdown-it, DOMPurify, the highlighter, and through it
// Mermaid) is a separate lazy chunk, so it is fetched only when formatted text is first shown. Until then the
// text itself is shown, unformatted.
import React from 'react';
import type { MarkdownProps } from './Markdown';
import { OpenFileContext } from './openFileContext';
import { plainText } from './plainText';

const Renderer = React.lazy(() => import('./Markdown'));

export type { MarkdownProps } from './Markdown';

export const MarkdownView: React.FC<MarkdownProps> = (props) => {
  const open = React.useContext(OpenFileContext);
  const inline = props.variant === 'inline';
  const Wrap = inline ? 'span' : 'div';
  return (
    <React.Suspense
      fallback={
        <Wrap data-testid={props.testId ?? 'markdown'} data-loading="true" style={inline ? undefined : { whiteSpace: 'pre-wrap' }}>
          {inline ? plainText(props.source) : props.source}
        </Wrap>
      }
    >
      <Renderer {...props} onOpenFile={props.onOpenFile ?? open} />
    </React.Suspense>
  );
};
