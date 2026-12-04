import React, { useMemo, useState } from 'react';
import { Box, Button, Typography } from '@mui/material';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import type { FacetTokens } from '../theme/facetTheme';
import { STATUS_VAR } from '../theme/tokens';
import type {
  BoardEntry,
  EvidenceRow,
  ControlResult,
  StepRun,
  Ticket,
  TicketRunState,
  TicketUsage,
} from '../types/prism';
import { MarkdownView } from '../markdown/MarkdownView';
import { MarkdownField } from '../markdown/MarkdownField';
import { OpenFileContext } from '../markdown/openFileContext';
import { authorLabel, formatClock, formatCost, formatUsage, kindLabel } from '../utils/format';
import { modelDisplayName, stepNoun } from '../utils/words';

/** A titled block of the Details panel. */
export const DetailsSection: React.FC<{
  tokens: FacetTokens;
  title: string;
  testId?: string;
  children: React.ReactNode;
  /** Tone of the frame: a section that asks something of the person gets the needs-you edge. */
  tone?: 'needsYou';
}> = ({ tokens, title, testId, children, tone }) => (
  <Box
    component="section"
    data-testid={testId}
    sx={{
      display: 'flex',
      flexDirection: 'column',
      gap: 0.75,
      ...(tone
        ? {
            p: 1.5,
            borderRadius: '6px',
            border: `1px solid ${tokens.border}`,
            borderLeft: `3px solid ${STATUS_VAR.needsYou.solid}`,
          }
        : {}),
    }}
  >
    <Typography component="h3" variant="subtitle2">
      {title}
    </Typography>
    {children}
  </Box>
);

const mono = (t: { prism: { mono: Record<string, string> } }) => ({ ...t.prism.mono });

interface DoneWhenProps {
  tokens: FacetTokens;
  ticket: Ticket;
}

/** The evidence the ticket's flow requires, with its status. Nothing without any. */
export const EvidenceSection: React.FC<{ tokens: FacetTokens; rows: EvidenceRow[] }> = ({ tokens, rows }) => {
  if (rows.length === 0) return null;
  return (
    <DetailsSection tokens={tokens} title="Required evidence" testId="inspector-evidence-section">
      <Box component="ul" sx={{ m: 0, pl: 2.5, display: 'flex', flexDirection: 'column', gap: 0.5 }}>
        {rows.map((r) => (
          <Typography component="li" variant="body2" key={r.name} data-testid={`evidence-${r.name}`}>
            <strong>{r.name}</strong>{' '}
            <span data-testid={`evidence-status-${r.name}`} style={{ color: r.status === 'present' ? 'var(--prism-status-ok-fg)' : 'var(--prism-status-error-fg)' }}>
              {r.status === 'present' ? 'present' : 'missing'}
            </span>
          </Typography>
        ))}
      </Box>
    </DetailsSection>
  );
};

/** What one run ended with, in words. */
function runResult(run: StepRun): string {
  if (run.model === 'commands') {
    return run.failed || run.result === 'failed'
      ? `failed${run.command ? `: ${run.command}` : ''}${run.exit_code != null ? ` (exit ${run.exit_code})` : ''}`
      : 'passed';
  }
  const said: Record<string, string> = {
    advance: 'finished',
    regress: 'sent it back',
    blocked: 'stopped: blocked',
    escalate_to_planning: 'asked the planner',
    error: 'ended with an error',
  };
  const words = said[run.result] ?? run.result;
  return run.failed && run.result !== 'regress' ? `${words}, then failed` : words;
}

/**
 * Every run of the ticket's steps (step, round, model, result), each with an "Open log" link that
 * opens its saved output in the app. Nothing without any run.
 */
export const RunsList: React.FC<{ tokens: FacetTokens; runs: StepRun[]; testId: string }> = ({
  tokens,
  runs,
  testId,
}) => {
  const openFile = React.useContext(OpenFileContext);
  if (runs.length === 0) return null;
  return (
    <Box component="ol" data-testid={testId} sx={{ m: 0, pl: 0, listStyle: 'none', display: 'flex', flexDirection: 'column', gap: 0.25 }}>
      {runs.map((run, idx) => (
        <Box
          component="li"
          key={idx}
          data-testid={`${testId}-row`}
          sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}
        >
          <Typography variant="body2" component="span">
            {stepNoun(run.state_id)}, round {run.round}
          </Typography>
          <Typography variant="body2" component="span" sx={{ color: tokens.textMuted }}>
            {run.model === 'commands' ? 'checks' : run.model}: {runResult(run)}
          </Typography>
          {run.log && openFile && (
            <Button
              size="small"
              sx={{ minWidth: 0, py: 0 }}
              data-testid={`${testId}-open-${idx}`}
              aria-label={`Open log: ${stepNoun(run.state_id)}, round ${run.round}`}
              onClick={() => openFile(run.log as string, '')}
            >
              Open log
            </Button>
          )}
        </Box>
      ))}
    </Box>
  );
};

/** The ticket's runs, in Details. */
export const RunsSection: React.FC<{ tokens: FacetTokens; ticketRunState: TicketRunState | null }> = ({
  tokens,
  ticketRunState,
}) => {
  const runs = ticketRunState?.runs ?? [];
  if (runs.length === 0) return null;
  return (
    <DetailsSection tokens={tokens} title={`Runs (${runs.length})`} testId="inspector-runs">
      <RunsList tokens={tokens} runs={runs} testId="inspector-runs-list" />
    </DetailsSection>
  );
};

/** The acceptance criteria, each one formatted text. */
export const DoneWhenSection: React.FC<DoneWhenProps> = ({ tokens, ticket }) => {
  const criteria = ticket.acceptance_criteria ?? [];
  return (
    <DetailsSection tokens={tokens} title="Done when" testId="inspector-acceptance-criteria">
      {criteria.length === 0 ? (
        <Typography variant="body2" sx={{ color: tokens.textMuted }}>
          No checks were written down for this ticket.
        </Typography>
      ) : (
        <Box component="ol" sx={{ m: 0, pl: 2.5, display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          {criteria.map((criterion, idx) => (
            <li key={idx} data-testid={`inspector-criterion-${idx}`}>
              <MarkdownView source={criterion} variant="message" compact />
            </li>
          ))}
        </Box>
      )}
    </DetailsSection>
  );
};

interface CostProps {
  tokens: FacetTokens;
  ticketUsage: TicketUsage | null;
  ticketRunState: TicketRunState | null;
}

/** What this ticket has cost so far, and how many agent runs it took. */
export const CostSection: React.FC<CostProps> = ({ tokens, ticketUsage, ticketRunState }) => {
  const sessions = Object.entries(ticketRunState?.sessions ?? {});
  const muted = { color: tokens.textMuted };
  return (
    <DetailsSection tokens={tokens} title="Cost so far" testId="inspector-usage">
      <Typography variant="body2" data-testid="inspector-usage-total">
        <strong>{ticketUsage ? formatUsage(ticketUsage.usage) : 'Nothing yet'}</strong>
      </Typography>
      {(ticketRunState?.cost_micro_usd ?? 0) > 0 && (
        <Typography variant="body2" data-testid="inspector-cost">
          Total for this ticket: <strong>{formatCost((ticketRunState?.cost_micro_usd ?? 0) / 1_000_000)}</strong>
        </Typography>
      )}
      <Typography variant="caption" sx={muted} data-testid="inspector-sessions">
        Agent runs: {ticketUsage?.fresh_dispatches ?? 0} new, {ticketUsage?.resumed_dispatches ?? 0}{' '}
        continued
        {typeof ticketRunState?.qa_rounds === 'number' && ticketRunState.qa_rounds > 0
          ? ` · sent back by the checks ${ticketRunState.qa_rounds}×`
          : ''}
      </Typography>
      {sessions.map(([role, session]) => (
        <Typography key={role} variant="caption" sx={muted}>
          {authorLabel(role)} used {modelDisplayName(session.model) || 'an unknown model'}:{' '}
          {session.dispatches} run{session.dispatches === 1 ? '' : 's'}, last at{' '}
          {formatClock(session.last_used_epoch_secs)}
        </Typography>
      ))}
    </DetailsSection>
  );
};

interface YourWorkProps {
  tokens: FacetTokens;
  ticket: Ticket;
  ticketRunState: TicketRunState | null;
  workspaceRoot: string;
  onSubmitTicket?: (ticketId: string, summary: string) => Promise<ControlResult>;
}

/** Only for a ticket the person builds: where to work, and the hand-in. */
export const YourWorkSection: React.FC<YourWorkProps> = ({
  tokens,
  ticket,
  ticketRunState,
  workspaceRoot,
  onSubmitTicket,
}) => {
  const [summary, setSummary] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);
  const worktreePath = workFolder(ticketRunState, workspaceRoot);

  const submit = async () => {
    if (!onSubmitTicket || !summary.trim()) return;
    setSubmitting(true);
    setNotice(null);
    try {
      const result = await onSubmitTicket(ticket.id, summary.trim());
      setSummary('');
      setNotice({ text: result.message, error: false });
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <DetailsSection tokens={tokens} title="Your work" testId="inspector-human-work" tone="needsYou">
      <Typography variant="body2" sx={{ color: tokens.textMuted }}>
        {worktreePath
          ? 'Make your changes in this folder. When you are done, say what you did and submit: review, checks and merging happen by themselves.'
          : 'Its work folder is prepared when the build reaches this ticket. Start the build, then come back here.'}
      </Typography>
      {worktreePath && (
        <Typography
          data-testid="inspector-worktree-path"
          sx={(t) => ({ ...mono(t), wordBreak: 'break-all', userSelect: 'all' })}
        >
          {worktreePath}
        </Typography>
      )}
      <MarkdownField
        placeholder="What did you change?"
        value={summary}
        onChange={setSummary}
        onSubmit={() => {
          if (!submitting && summary.trim() && onSubmitTicket && ticket.status === 'awaiting_human') void submit();
        }}
        testId="inspector-submit-summary"
        ariaLabel="What did you change?"
      />
      <Button
        variant="contained"
        size="small"
        data-testid="inspector-submit-for-qa-btn"
        disabled={submitting || !summary.trim() || !onSubmitTicket || ticket.status !== 'awaiting_human'}
        onClick={() => void submit()}
        sx={{ alignSelf: 'flex-end' }}
      >
        {submitting ? 'Submitting…' : 'Submit for checks'}
      </Button>
      {ticket.status !== 'awaiting_human' && (
        <Typography variant="caption" sx={{ color: tokens.textMuted }}>
          You can submit once this ticket shows &ldquo;Waiting for you&rdquo;.
        </Typography>
      )}
      {notice && (
        <Typography
          data-testid="inspector-submit-notice"
          variant="caption"
          role={notice.error ? 'alert' : 'status'}
          sx={{ color: notice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
        >
          {notice.text}
        </Typography>
      )}
    </DetailsSection>
  );
};

/** The work folder of a ticket, as an absolute path, or null before the build has made it. */
export function workFolder(ticketRunState: TicketRunState | null, workspaceRoot: string): string | null {
  const path = ticketRunState?.worktree_path;
  if (!path) return null;
  return path.startsWith('/') ? path : `${workspaceRoot}/${path}`;
}

interface ConversationProps {
  tokens: FacetTokens;
  ticket: Ticket;
  boardEntries: BoardEntry[];
}

/** Everything said about this ticket in the Activity feed. */
export const ConversationSection: React.FC<ConversationProps> = ({ tokens, ticket, boardEntries }) => {
  const thread = useMemo(
    () => boardEntries.filter((e) => e.subject === ticket.id),
    [boardEntries, ticket.id],
  );
  return (
    <DetailsSection tokens={tokens} title={`Conversation (${thread.length})`} testId="inspector-thread">
      {thread.length === 0 ? (
        <Typography variant="body2" sx={{ color: tokens.textMuted }}>
          Nothing has been said about this ticket yet. Add a note for the planner above.
        </Typography>
      ) : (
        thread.slice(-30).map((entry) => (
          <Box
            key={entry.id}
            data-testid={`inspector-thread-entry-${entry.id}`}
            sx={{ borderTop: `1px solid ${tokens.border}`, pt: 0.5 }}
          >
            <Typography variant="caption" sx={{ color: tokens.textMuted, display: 'block' }}>
              <strong style={{ color: tokens.textPrimary }}>{authorLabel(entry.author_role)}</strong> ·{' '}
              {kindLabel(entry.kind)} · {formatClock(entry.timestamp_epoch_secs)}
            </Typography>
            <Box sx={{ maxHeight: 140, overflowY: 'auto' }}>
              <MarkdownView source={entry.body} variant="message" compact />
            </Box>
          </Box>
        ))
      )}
    </DetailsSection>
  );
};

interface InternalsProps {
  tokens: FacetTokens;
  ticket: Ticket;
  boardEntries: BoardEntry[];
  ticketRunState: TicketRunState | null;
  workspaceRoot: string;
  contextCeiling: number;
  open: boolean;
  onToggle: () => void;
}

const Row: React.FC<{ label: string; children: React.ReactNode; code?: boolean }> = ({
  label,
  children,
  code,
}) => (
  <>
    <Typography variant="caption" sx={{ color: 'text.secondary' }}>
      {label}
    </Typography>
    <Typography
      variant="caption"
      component="div"
      sx={(t) => ({ ...(code ? mono(t) : {}), wordBreak: 'break-all', minWidth: 0 })}
    >
      {children}
    </Typography>
  </>
);

/**
 * The closed "Details" disclosure: step id, work folder, what it builds on, the files it owns
 * and every other internal field. Always in the page (hidden while closed) so a command can
 * scroll to it and a test can read it.
 */
export const InternalsDisclosure: React.FC<InternalsProps> = ({
  tokens,
  ticket,
  boardEntries,
  ticketRunState,
  workspaceRoot,
  contextCeiling,
  open,
  onToggle,
}) => {
  const ownedPaths = ticket.owned_paths ?? [];
  const folder = workFolder(ticketRunState, workspaceRoot);
  // What each finished parent handed over: its latest `handoff` entry.
  const parentHandoffs = useMemo(
    () =>
      ticket.depends_on.map((parentId) => ({
        parentId,
        entry:
          [...boardEntries].reverse().find((e) => e.subject === parentId && e.kind === 'handoff') ?? null,
      })),
    [boardEntries, ticket.depends_on],
  );
  return (
    <Box component="section" data-testid="inspector-details">
      <Button
        size="small"
        data-testid="inspector-details-toggle"
        aria-expanded={open}
        aria-controls="inspector-internals"
        onClick={onToggle}
        endIcon={
          <ExpandMoreIcon
            sx={{ transform: open ? 'rotate(180deg)' : 'none', transition: 'transform 120ms' }}
          />
        }
        sx={{ color: tokens.textMuted, px: 0 }}
      >
        Details
      </Button>
      <Box
        id="inspector-internals"
        data-testid="inspector-internals"
        hidden={!open}
        sx={{ display: open ? 'flex' : 'none', flexDirection: 'column', gap: 1.5, pt: 0.5 }}
      >
        <Box sx={{ display: 'grid', gridTemplateColumns: '96px minmax(0, 1fr)', gap: 0.75 }}>
          <Row label="Step id" code>
            {ticket.implementation_state}
          </Row>
          <Row label="Status id" code>
            {ticket.status}
          </Row>
          <Row label="Work folder" code>
            {folder ?? ticket.worktree_branch ?? 'not made yet'}
          </Row>
          {ticket.worktree_branch && (
            <Row label="Branch" code>
              {ticket.worktree_branch}
            </Row>
          )}
          <Row label="Builds on">{ticket.depends_on.length > 0 ? ticket.depends_on.join(', ') : 'nothing'}</Row>
          <Row label="Layers">{ticket.layers_impacted.join(', ') || 'none'}</Row>
          <Row label="Model id" code>
            {ticket.model_assignment.model}
          </Row>
          <Row label="Context budget">
            {ticket.model_assignment.context_tokens.toLocaleString()} / {contextCeiling.toLocaleString()}{' '}
            tokens
          </Row>
        </Box>

        <Box data-testid="inspector-owned-paths" sx={{ display: 'flex', flexDirection: 'column', gap: 0.25 }}>
          <Typography variant="caption" sx={{ color: tokens.textMuted }}>
            Files it owns
          </Typography>
          {ownedPaths.length === 0 ? (
            <Typography variant="caption">None listed.</Typography>
          ) : (
            ownedPaths.map((path) => (
              <Typography key={path} sx={(t) => ({ ...mono(t), wordBreak: 'break-all' })}>
                {path}
              </Typography>
            ))
          )}
        </Box>

        {parentHandoffs.length > 0 && (
          <Box data-testid="inspector-parent-handoffs" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
            <Typography variant="caption" sx={{ color: tokens.textMuted }}>
              What it builds on
            </Typography>
            {parentHandoffs.map(({ parentId, entry }) => (
              <Box key={parentId} data-testid={`inspector-handoff-${parentId}`}>
                <Typography variant="caption" sx={{ fontWeight: 600 }}>
                  {parentId}
                </Typography>
                {entry ? (
                  <MarkdownView source={entry.body} variant="message" compact />
                ) : (
                  <Typography variant="caption" sx={{ color: tokens.textMuted, display: 'block' }}>
                    Not finished yet: nothing handed over.
                  </Typography>
                )}
              </Box>
            ))}
          </Box>
        )}
      </Box>
    </Box>
  );
};
