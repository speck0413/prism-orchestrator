import React, { useMemo, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  BoardEntry,
  ControlResult,
  Ticket,
  TicketRunState,
  TicketUsage,
} from '../types/prism';
import { authorLabel, formatClock, formatUsage, kindLabel } from '../utils/format';

interface TicketDetailSectionsProps {
  tokens: FacetTokens;
  ticket: Ticket;
  boardEntries: BoardEntry[];
  ticketUsage: TicketUsage | null;
  ticketRunState: TicketRunState | null;
  workspaceRoot: string;
  onSubmitTicket?: (ticketId: string, summary: string) => Promise<ControlResult>;
}

/** Acceptance criteria, owned paths, the human hand-in, cost, parent handoffs and the thread. */
export const TicketDetailSections: React.FC<TicketDetailSectionsProps> = ({
  tokens,
  ticket,
  boardEntries,
  ticketUsage,
  ticketRunState,
  workspaceRoot,
  onSubmitTicket,
}) => {
  const [summary, setSummary] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [submitNotice, setSubmitNotice] = useState<{ text: string; error: boolean } | null>(null);

  const cardSx = {
    p: 1.5,
    borderRadius: '3px',
    bgcolor: tokens.contentBg,
    border: `1px solid ${tokens.border}`,
    display: 'flex',
    flexDirection: 'column',
    gap: 0.75,
  };
  const titleSx = { fontSize: '12px', fontWeight: 600 };
  const mutedSx = { fontSize: '12px', color: tokens.textMuted };

  const thread = useMemo(
    () => boardEntries.filter((e) => e.subject === ticket.id),
    [boardEntries, ticket.id],
  );
  // What each finished parent handed over: its latest `handoff` entry.
  const parentHandoffs = useMemo(
    () =>
      ticket.depends_on.map((parentId) => ({
        parentId,
        entry:
          [...boardEntries]
            .reverse()
            .find((e) => e.subject === parentId && e.kind === 'handoff') ?? null,
      })),
    [boardEntries, ticket.depends_on],
  );

  const criteria = ticket.acceptance_criteria ?? [];
  const ownedPaths = ticket.owned_paths ?? [];
  const isHuman = ticket.assignee === 'human';
  const sessions = Object.entries(ticketRunState?.sessions ?? {});
  const worktreePath = ticketRunState?.worktree_path
    ? ticketRunState.worktree_path.startsWith('/')
      ? ticketRunState.worktree_path
      : `${workspaceRoot}/${ticketRunState.worktree_path}`
    : null;

  const handleSubmit = async () => {
    if (!onSubmitTicket || !summary.trim()) return;
    setSubmitting(true);
    setSubmitNotice(null);
    try {
      const result = await onSubmitTicket(ticket.id, summary.trim());
      setSummary('');
      setSubmitNotice({ text: result.message, error: false });
    } catch (err) {
      setSubmitNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <>
      <Box sx={cardSx} data-testid="inspector-acceptance-criteria">
        <Typography sx={titleSx}>Done when</Typography>
        {criteria.length === 0 ? (
          <Typography sx={mutedSx}>No acceptance criteria were recorded for this slice.</Typography>
        ) : (
          <Box component="ol" sx={{ m: 0, pl: 2.5, fontSize: '12px' }}>
            {criteria.map((criterion, idx) => (
              <li key={idx} data-testid={`inspector-criterion-${idx}`}>
                {criterion}
              </li>
            ))}
          </Box>
        )}
      </Box>

      <Box sx={cardSx} data-testid="inspector-owned-paths">
        <Typography sx={titleSx}>Files this slice owns</Typography>
        {ownedPaths.length === 0 ? (
          <Typography sx={mutedSx}>None listed.</Typography>
        ) : (
          ownedPaths.map((path) => (
            <Typography
              key={path}
              sx={{ fontSize: '12px', fontFamily: 'ui-monospace, Menlo, monospace', wordBreak: 'break-all' }}
            >
              {path}
            </Typography>
          ))
        )}
      </Box>

      {isHuman && (
        <Box
          sx={{ ...cardSx, border: '1px solid var(--prism-status-needs-you-fg)' }}
          data-testid="inspector-human-work"
        >
          <Typography sx={{ ...titleSx, color: 'var(--prism-status-needs-you-fg)' }}>This slice is yours</Typography>
          <Typography sx={mutedSx}>
            {worktreePath
              ? 'Make your changes in this folder. When you are done, describe what you did and submit: review, checks and merging happen automatically.'
              : 'Its work folder is prepared when the build reaches this slice. Start the build, then come back here.'}
          </Typography>
          {worktreePath && (
            <Typography
              data-testid="inspector-worktree-path"
              sx={{
                fontSize: '12px',
                fontFamily: 'ui-monospace, Menlo, monospace',
                wordBreak: 'break-all',
                userSelect: 'all',
              }}
            >
              {worktreePath}
            </Typography>
          )}
          <TextField
            size="small"
            multiline
            minRows={2}
            placeholder="What did you change?"
            value={summary}
            onChange={(e) => setSummary(e.target.value)}
            inputProps={{ 'data-testid': 'inspector-submit-summary' }}
            sx={{ '& .MuiInputBase-root': { fontSize: '12px', bgcolor: tokens.panelBg, p: 1 } }}
          />
          <Button
            variant="contained"
            size="small"
            data-testid="inspector-submit-for-qa-btn"
            disabled={
              submitting || !summary.trim() || !onSubmitTicket || ticket.status !== 'awaiting_human'
            }
            onClick={() => void handleSubmit()}
            sx={{ height: 28, alignSelf: 'flex-end' }}
          >
            {submitting ? 'Submitting…' : 'Submit for QA'}
          </Button>
          {ticket.status !== 'awaiting_human' && (
            <Typography sx={{ ...mutedSx, fontSize: '12px' }}>
              You can submit once this slice shows &ldquo;Waiting for you&rdquo;.
            </Typography>
          )}
          {submitNotice && (
            <Typography
              data-testid="inspector-submit-notice"
              sx={{ fontSize: '12px', color: submitNotice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
            >
              {submitNotice.text}
            </Typography>
          )}
        </Box>
      )}

      <Box sx={cardSx} data-testid="inspector-usage">
        <Typography sx={titleSx}>Effort so far</Typography>
        <Typography sx={mutedSx} data-testid="inspector-usage-total">
          Tokens and cost:{' '}
          <strong style={{ color: tokens.textPrimary }}>
            {ticketUsage ? formatUsage(ticketUsage.usage) : 'nothing yet'}
          </strong>
        </Typography>
        <Typography sx={mutedSx} data-testid="inspector-sessions">
          Agent runs:{' '}
          <strong style={{ color: tokens.textPrimary }}>
            {ticketUsage?.fresh_dispatches ?? 0} new, {ticketUsage?.resumed_dispatches ?? 0} continued
          </strong>
          {typeof ticketRunState?.qa_rounds === 'number' && ticketRunState.qa_rounds > 0
            ? ` · sent back by QA ${ticketRunState.qa_rounds}×`
            : ''}
        </Typography>
        {sessions.map(([role, session]) => (
          <Typography key={role} sx={{ ...mutedSx, fontSize: '12px' }}>
            {authorLabel(role)} session on {session.model || 'unknown model'}: {session.dispatches}{' '}
            run{session.dispatches === 1 ? '' : 's'}, last used{' '}
            {formatClock(session.last_used_epoch_secs)}
          </Typography>
        ))}
      </Box>

      {parentHandoffs.length > 0 && (
        <Box sx={cardSx} data-testid="inspector-parent-handoffs">
          <Typography sx={titleSx}>What it builds on</Typography>
          {parentHandoffs.map(({ parentId, entry }) => (
            <Box key={parentId} data-testid={`inspector-handoff-${parentId}`}>
              <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>{parentId}</Typography>
              <Typography sx={{ ...mutedSx, whiteSpace: 'pre-wrap' }}>
                {entry ? entry.body : 'Not finished yet: nothing handed over.'}
              </Typography>
            </Box>
          ))}
        </Box>
      )}

      <Box sx={cardSx} data-testid="inspector-thread">
        <Typography sx={titleSx}>Thread ({thread.length})</Typography>
        {thread.length === 0 ? (
          <Typography sx={mutedSx}>
            Nothing has been said about this slice yet. Use the Agent Chat tab to leave a note.
          </Typography>
        ) : (
          thread.slice(-30).map((entry) => (
            <Box
              key={entry.id}
              data-testid={`inspector-thread-entry-${entry.id}`}
              sx={{ borderTop: `1px solid ${tokens.border}`, pt: 0.5 }}
            >
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                <strong style={{ color: tokens.textPrimary }}>{authorLabel(entry.author_role)}</strong>{' '}
                · {kindLabel(entry.kind)} · {formatClock(entry.timestamp_epoch_secs)}
              </Typography>
              <Typography
                sx={{
                  fontSize: '12px',
                  whiteSpace: 'pre-wrap',
                  wordBreak: 'break-word',
                  display: '-webkit-box',
                  WebkitLineClamp: 6,
                  WebkitBoxOrient: 'vertical',
                  overflow: 'hidden',
                }}
              >
                {entry.body}
              </Typography>
            </Box>
          ))
        )}
      </Box>
    </>
  );
};
