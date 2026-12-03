// A diagram block: placeholder until it scrolls into view, then Mermaid (a lazy chunk) draws it into an
// isolated container. A mistake in the text shows the designed error box, never a crash.
import React from 'react';
import { Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, useTheme } from '@mui/material';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import type { DiagramResult } from './mermaid';
import type { ResolvedThemeMode } from '../theme/tokens';
import { copyText } from './copy';

type State =
  | { phase: 'waiting' }
  | { phase: 'drawing' }
  | { phase: 'done'; result: DiagramResult }
  | { phase: 'unavailable' };

/** One plain sentence for the parser messages we can map; otherwise a generic line. */
function plainSentence(message: string): string {
  if (/maxTextSize|Maximum text size/i.test(message)) return 'The diagram is too large to draw';
  if (/maxEdges|Maximum edges/i.test(message)) return 'The diagram has too many connections to draw';
  if (/Expecting 'SQE'|got 'PS'|Unterminated|EOF/i.test(message)) return 'A box is opened with [ and never closed';
  return 'The diagram text could not be understood';
}

export const MermaidDiagram: React.FC<{ source: string }> = ({ source }) => {
  const theme = useTheme();
  const mode: ResolvedThemeMode = theme.palette.mode === 'dark' ? 'dark' : 'light';
  const hostRef = React.useRef<HTMLDivElement>(null);
  const [visible, setVisible] = React.useState(typeof IntersectionObserver === 'undefined');
  const [state, setState] = React.useState<State>({ phase: 'waiting' });
  const [retry, setRetry] = React.useState(0);
  const [open, setOpen] = React.useState(false);
  const [copied, setCopied] = React.useState(false);

  React.useEffect(() => {
    const el = hostRef.current;
    if (visible || !el) return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          observer.disconnect();
        }
      },
      { rootMargin: '200px' },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [visible]);

  React.useEffect(() => {
    if (!visible) return undefined;
    let cancelled = false;
    setState((s) => (s.phase === 'done' ? s : { phase: 'drawing' }));
    import('./mermaid')
      .then((m) => m.renderDiagram(source, mode))
      .then((result) => {
        if (!cancelled) setState({ phase: 'done', result });
      })
      .catch(() => {
        if (!cancelled) setState({ phase: 'unavailable' });
      });
    return () => {
      cancelled = true;
    };
  }, [visible, source, mode, retry]);

  const firstLine = source.split('\n').find((l) => l.trim()) ?? '';
  const result = state.phase === 'done' ? state.result : null;
  const sourceBlock = (
    <pre className="md-diagram-source">
      <code>{source}</code>
    </pre>
  );

  return (
    <div ref={hostRef} className="md-diagram-body" data-testid="md-diagram" data-phase={state.phase}>
      {(state.phase === 'waiting' || state.phase === 'drawing') && (
        <div className="md-diagram-wait" role="status">
          Drawing the diagram…
        </div>
      )}
      {state.phase === 'unavailable' && (
        <>
          <div className="md-diagram-error" role="alert" data-testid="md-diagram-unavailable">
            <ErrorOutlineIcon fontSize="small" />
            <div>
              <strong>Diagrams cannot be drawn right now</strong>
              <div>
                <Button size="small" onClick={() => setRetry((n) => n + 1)}>
                  Try again
                </Button>
              </div>
            </div>
          </div>
          {sourceBlock}
        </>
      )}
      {result && 'svg' in result && (
        <>
          <Box
            className="md-diagram-svg"
            role="img"
            aria-label={`Diagram: ${firstLine}`}
            tabIndex={0}
            onClick={() => setOpen(true)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                setOpen(true);
              }
            }}
            dangerouslySetInnerHTML={{ __html: result.svg }}
          />
          <Dialog open={open} onClose={() => setOpen(false)} maxWidth="lg" fullWidth>
            <DialogTitle>Diagram</DialogTitle>
            <DialogContent>
              <Box className="md-diagram-svg md-diagram-full" dangerouslySetInnerHTML={{ __html: result.svg }} />
            </DialogContent>
            <DialogActions>
              <Button
                onClick={() => {
                  void copyText(source).then((ok) => {
                    setCopied(ok);
                    window.setTimeout(() => setCopied(false), 1500);
                  });
                }}
              >
                {copied ? 'Copied' : 'Copy the diagram text'}
              </Button>
              <Button onClick={() => setOpen(false)}>Close</Button>
            </DialogActions>
          </Dialog>
        </>
      )}
      {result && 'error' in result && (
        <>
          <div className="md-diagram-error" role="alert" data-testid="md-diagram-error">
            <ErrorOutlineIcon fontSize="small" />
            <div>
              <strong>{result.line ? `This diagram has a mistake on line ${result.line}` : 'This diagram has a mistake'}</strong>
              <div>{plainSentence(result.error)}</div>
              <details>
                <summary>Details</summary>
                <pre>{result.error}</pre>
              </details>
            </div>
          </div>
          {sourceBlock}
        </>
      )}
    </div>
  );
};

export default MermaidDiagram;
