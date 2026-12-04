import { MarkdownView } from '../markdown/MarkdownView';
import { MarkdownField } from '../markdown/MarkdownField';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Box, Button, Typography } from '@mui/material';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import type { FacetTokens } from '../theme/facetTheme';
import { EmptyState } from './common/EmptyState';
import ForumOutlinedIcon from '@mui/icons-material/ForumOutlined';
import FilterAltOffOutlinedIcon from '@mui/icons-material/FilterAltOffOutlined';
import type {
  BoardEntry,
  ControlResult,
  ReleaseMilestone,
  Ticket,
} from '../types/prism';
import {
  AUTHOR_GROUPS,
  BOARD_KINDS,
  authorGroup,
  authorLabel,
  formatClock,
  formatUsage,
  kindLabel,
} from '../utils/format';

interface BoardViewProps {
  tokens: FacetTokens;
  entries: BoardEntry[];
  tickets: Ticket[];
  milestones: ReleaseMilestone[];
  /** True while a run is active: comments are then applied by the run a moment later. */
  runActive: boolean;
  onPostComment: (subject: string, body: string) => Promise<ControlResult>;
  /** Replace a decision PRISM took itself (option number as text, or the person's own words). */
  onOverrideDecision?: (decisionId: string, choice: string) => Promise<ControlResult>;
  onSelectTicket: (ticketId: string) => void;
  /** Filter the list to one ticket ("Show in Activity" on a card); a new `n` applies it again. */
  subjectRequest?: { subject: string; n: number } | null;
}

const GROUP_COLORS: Record<string, string> = {
  planner: 'var(--prism-status-needs-you-fg)',
  implementer: 'var(--prism-status-running-fg)',
  qa: 'var(--prism-status-needs-you-fg)',
  e2e: 'var(--prism-status-ok-fg)',
  orchestrator: 'var(--prism-status-waiting-fg)',
  human: 'var(--prism-status-error-fg)',
};

const selectSx = (tokens: FacetTokens) => ({
  height: 26,
  fontSize: '12px',
  padding: '0 6px',
  borderRadius: '3px',
  border: `1px solid ${tokens.border}`,
  backgroundColor: tokens.contentBg,
  color: tokens.textPrimary,
  maxWidth: 220,
});

function metaString(entry: BoardEntry, key: string): string | null {
  const value = entry.metadata?.[key];
  if (value === undefined || value === null) return null;
  return typeof value === 'string' ? value : JSON.stringify(value);
}

function changedFiles(entry: BoardEntry): string[] {
  const value = entry.metadata?.changed_files;
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : [];
}

export const BoardView: React.FC<BoardViewProps> = ({
  tokens,
  entries,
  tickets,
  milestones,
  runActive,
  onPostComment,
  onOverrideDecision,
  onSelectTicket,
  subjectRequest = null,
}) => {
  const [subjectFilter, setSubjectFilter] = useState(subjectRequest?.subject ?? 'all');
  useEffect(() => {
    if (subjectRequest) setSubjectFilter(subjectRequest.subject);
  }, [subjectRequest]);
  const [roleFilter, setRoleFilter] = useState('all');
  const [kindFilter, setKindFilter] = useState('all');
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [commentSubject, setCommentSubject] = useState('general');
  const [commentBody, setCommentBody] = useState('');
  const [sending, setSending] = useState(false);
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);
  const feedRef = useRef<HTMLDivElement | null>(null);
  const stickToBottom = useRef(true);

  const ticketById = useMemo(() => new Map(tickets.map((t) => [t.id, t])), [tickets]);

  const visible = useMemo(() => {
    return entries.filter((entry) => {
      if (subjectFilter !== 'all') {
        if (subjectFilter.startsWith('milestone:')) {
          const milestoneId = subjectFilter.slice('milestone:'.length);
          const inMilestone =
            entry.subject === subjectFilter ||
            ticketById.get(entry.subject)?.milestone_id === milestoneId;
          if (!inMilestone) return false;
        } else if (entry.subject !== subjectFilter) {
          return false;
        }
      }
      if (roleFilter !== 'all' && authorGroup(entry.author_role) !== roleFilter) return false;
      if (kindFilter !== 'all' && entry.kind !== kindFilter) return false;
      return true;
    });
  }, [entries, subjectFilter, roleFilter, kindFilter, ticketById]);

  // Newest at the bottom, like a chat: follow new entries unless the user scrolled up.
  useEffect(() => {
    const feed = feedRef.current;
    if (feed && stickToBottom.current) {
      feed.scrollTop = feed.scrollHeight;
    }
  }, [visible.length]);

  const handleSend = async () => {
    const body = commentBody.trim();
    if (!body) return;
    setSending(true);
    setNotice(null);
    try {
      const result = await onPostComment(commentSubject, body);
      setCommentBody('');
      stickToBottom.current = true;
      setNotice({ text: result.message, error: false });
    } catch (err) {
      setNotice({ text: err instanceof Error ? err.message : String(err), error: true });
    } finally {
      setSending(false);
    }
  };

  const subjectLabel = (subject: string): string => {
    if (subject === 'general') return 'General';
    if (subject.startsWith('milestone:')) {
      const id = subject.slice('milestone:'.length);
      const milestone = milestones.find((m) => m.id === id);
      return milestone ? `Milestone ${milestone.version}` : `Milestone ${id}`;
    }
    return subject;
  };

  return (
    <Box
      data-testid="view-board"
      sx={{ height: '100%', display: 'flex', flexDirection: 'column', overflow: 'hidden' }}
    >
      {/* Filters */}
      <Box
        sx={{
          px: 3,
          py: 1,
          display: 'flex',
          alignItems: 'center',
          gap: 1.5,
          flexWrap: 'wrap',
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
        }}
      >
        <Typography sx={{ fontSize: '13px', fontWeight: 600, mr: 1 }}>Agent Chat</Typography>
        <label style={{ fontSize: 12, color: tokens.textMuted }}>
          Show{' '}
          <select
className="prism-select"
            data-testid="board-filter-subject"
            aria-label="Filter by ticket or milestone"
            value={subjectFilter}
            onChange={(e) => setSubjectFilter(e.target.value)}
            style={selectSx(tokens)}
          >
            <option value="all">Everything</option>
            <option value="general">General channel</option>
            {milestones.map((m) => (
              <option key={m.id} value={`milestone:${m.id}`}>
                Milestone {m.version} — {m.label}
              </option>
            ))}
            {tickets.map((t) => (
              <option key={t.id} value={t.id}>
                {t.id} — {t.title}
              </option>
            ))}
          </select>
        </label>
        <label style={{ fontSize: 12, color: tokens.textMuted }}>
          From{' '}
          <select
className="prism-select"
            data-testid="board-filter-role"
            aria-label="Filter by author"
            value={roleFilter}
            onChange={(e) => setRoleFilter(e.target.value)}
            style={selectSx(tokens)}
          >
            <option value="all">Everyone</option>
            {AUTHOR_GROUPS.map((g) => (
              <option key={g.id} value={g.id}>
                {g.label}
              </option>
            ))}
          </select>
        </label>
        <label style={{ fontSize: 12, color: tokens.textMuted }}>
          Kind{' '}
          <select
className="prism-select"
            data-testid="board-filter-kind"
            aria-label="Filter by kind of entry"
            value={kindFilter}
            onChange={(e) => setKindFilter(e.target.value)}
            style={selectSx(tokens)}
          >
            <option value="all">All kinds</option>
            {BOARD_KINDS.map((k) => (
              <option key={k.id} value={k.id}>
                {k.label}
              </option>
            ))}
          </select>
        </label>
        <Typography
          data-testid="board-count"
          sx={{ fontSize: '12px', color: tokens.textMuted, ml: 'auto' }}
        >
          {visible.length} of {entries.length} entries
          {runActive ? ' · live' : ''}
        </Typography>
      </Box>

      {/* Feed */}
      <Box
        ref={feedRef}
        data-testid="board-feed"
        onScroll={(e) => {
          const el = e.currentTarget;
          stickToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
        sx={{
          flex: 1,
          minHeight: 0,
          overflowY: 'auto',
          px: 3,
          py: 1.5,
          display: 'flex',
          flexDirection: 'column',
          gap: 0.75,
        }}
      >
        {visible.length === 0 && (
          <EmptyState
            testId="board-empty"
            icon={entries.length === 0 ? <ForumOutlinedIcon /> : <FilterAltOffOutlinedIcon />}
            title={entries.length === 0 ? 'Nothing in Agent Chat yet' : 'No entries match these filters'}
            sentence={
              entries.length === 0
                ? 'When the build runs, every attempt, review, check and decision shows up here, and you can leave notes for the agents below.'
                : 'Clear a filter to see more entries.'
            }
          />
        )}
        {visible.map((entry) => {
          const group = authorGroup(entry.author_role);
          const isOpen = expanded[entry.id] ?? false;
          const files = changedFiles(entry);
          const command = metaString(entry, 'command');
          const exitCode = entry.metadata?.exit_code;
          const outputTail = metaString(entry, 'output_tail');
          const outcome = metaString(entry, 'outcome');
          const isTicket = ticketById.has(entry.subject);
          const failed =
            outcome === 'rejected' ||
            outcome === 'changes_requested' ||
            outcome === 'failed' ||
            (typeof exitCode === 'number' && exitCode !== 0);
          return (
            <Box
              key={entry.id}
              data-testid={`board-entry-${entry.id}`}
              data-kind={entry.kind}
              data-subject={entry.subject}
              data-author={group}
              sx={{
                borderLeft: `3px solid ${GROUP_COLORS[group]}`,
                bgcolor: group === 'human' ? tokens.hoverBg : tokens.panelBg,
                border: `1px solid ${failed ? 'var(--prism-status-error-fg)' : tokens.border}`,
                borderLeftWidth: 3,
                borderLeftColor: GROUP_COLORS[group],
                borderRadius: '3px',
                px: 1.5,
                py: 0.75,
                // Lines stay readable on wide and 4K windows.
                width: '100%',
                maxWidth: '110ch',
              }}
            >
              <Box
                component="button"
                type="button"
                data-testid={`board-entry-toggle-${entry.id}`}
                aria-expanded={isOpen}
                onClick={() => setExpanded((prev) => ({ ...prev, [entry.id]: !isOpen }))}
                sx={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 1,
                  width: '100%',
                  border: 'none',
                  bgcolor: 'transparent',
                  color: 'inherit',
                  p: 0,
                  cursor: 'pointer',
                  textAlign: 'left',
                  fontSize: '12px',
                }}
              >
                {isOpen ? (
                  <ExpandMoreIcon sx={{ fontSize: 14 }} />
                ) : (
                  <ChevronRightIcon sx={{ fontSize: 14 }} />
                )}
                <strong style={{ color: GROUP_COLORS[group] }}>{authorLabel(entry.author_role)}</strong>
                <span
                  style={{
                    padding: '0 6px',
                    borderRadius: 2,
                    background: tokens.chipBg,
                    border: `1px solid ${tokens.border}`,
                  }}
                >
                  {kindLabel(entry.kind)}
                  {outcome ? ` · ${outcome.replace('_', ' ')}` : ''}
                </span>
                <span style={{ fontWeight: 600 }}>{subjectLabel(entry.subject)}</span>
                <span style={{ color: tokens.textMuted, marginLeft: 'auto', flexShrink: 0 }}>
                  {formatClock(entry.timestamp_epoch_secs)}
                </span>
              </Box>
              <Typography
                sx={{
                  fontSize: '12px',
                  mt: 0.5,
                  wordBreak: 'break-word',
                  ...(isOpen
                    ? {}
                    : {
                        display: '-webkit-box',
                        WebkitLineClamp: 3,
                        WebkitBoxOrient: 'vertical',
                        overflow: 'hidden',
                      }),
                }}
              >
                <MarkdownView
                  source={entry.body}
                  variant={isOpen ? 'message' : 'inline'}
                  compact
                  testId={`board-entry-text-${entry.id}`}
                />
              </Typography>
              {outcome === 'decision_auto' && onOverrideDecision && (
                <Box
                  data-testid={`board-entry-override-${entry.id}`}
                  sx={{ mt: 0.75, display: 'flex', flexWrap: 'wrap', gap: 0.75, alignItems: 'center' }}
                >
                  <span style={{ fontSize: 12, color: tokens.textMuted }}>Override with:</span>
                  {(Array.isArray(entry.metadata?.options) ? (entry.metadata?.options as string[]) : []).map(
                    (option, index) => (
                      <Button
                        key={option}
                        size="small"
                        variant="outlined"
                        data-testid={`board-entry-override-${entry.id}-${index + 1}`}
                        onClick={async () => {
                          try {
                            const result = await onOverrideDecision(
                              metaString(entry, 'decision_id') ?? '',
                              String(index + 1),
                            );
                            setNotice({ text: result.message, error: false });
                          } catch (err) {
                            setNotice({
                              text: err instanceof Error ? err.message : String(err),
                              error: true,
                            });
                          }
                        }}
                        sx={{ textTransform: 'none', fontSize: '12px' }}
                      >
                        {index + 1}. {option}
                      </Button>
                    ),
                  )}
                </Box>
              )}
              {isOpen && (
                <Box
                  data-testid={`board-entry-details-${entry.id}`}
                  sx={{
                    mt: 1,
                    pt: 1,
                    borderTop: `1px dashed ${tokens.border}`,
                    display: 'grid',
                    gridTemplateColumns: '110px 1fr',
                    rowGap: 0.5,
                    columnGap: 1,
                    fontSize: '12px',
                  }}
                >
                  <span style={{ color: tokens.textMuted }}>Model</span>
                  <span>{entry.author_model ?? (group === 'human' ? 'a person' : 'not recorded')}</span>
                  <span style={{ color: tokens.textMuted }}>Step</span>
                  <span>{entry.state_id ?? '—'}</span>
                  <span style={{ color: tokens.textMuted }}>Tokens and cost</span>
                  <span data-testid={`board-entry-usage-${entry.id}`}>
                    {entry.usage
                      ? formatUsage(entry.usage)
                      : entry.kind === 'attempt' || entry.kind === 'review'
                        ? 'not reported for this dispatch'
                        : '—'}
                  </span>
                  {files.length > 0 && (
                    <>
                      <span style={{ color: tokens.textMuted }}>Changed files</span>
                      <span style={{ fontFamily: 'ui-monospace, Menlo, monospace', whiteSpace: 'pre-line' }}>
                        {files.join('\n')}
                      </span>
                    </>
                  )}
                  {command && (
                    <>
                      <span style={{ color: tokens.textMuted }}>Check command</span>
                      <span style={{ fontFamily: 'ui-monospace, Menlo, monospace' }}>
                        {command}
                        {typeof exitCode === 'number' ? ` (exit ${exitCode})` : ''}
                      </span>
                    </>
                  )}
                  {outputTail && (
                    <>
                      <span style={{ color: tokens.textMuted }}>Output (end)</span>
                      <Box
                        component="pre"
                        sx={{
                          m: 0,
                          p: 1,
                          maxHeight: 160,
                          overflow: 'auto',
                          bgcolor: tokens.contentBg,
                          border: `1px solid ${tokens.border}`,
                          fontSize: '12px',
                          whiteSpace: 'pre-wrap',
                        }}
                      >
                        {outputTail}
                      </Box>
                    </>
                  )}
                  {isTicket && (
                    <>
                      <span style={{ color: tokens.textMuted }}>Ticket</span>
                      <span>
                        <Box
                          component="button"
                          type="button"
                          data-testid={`board-entry-open-ticket-${entry.id}`}
                          onClick={() => onSelectTicket(entry.subject)}
                          sx={{
                            border: 'none',
                            bgcolor: 'transparent',
                            color: tokens.focusRing,
                            cursor: 'pointer',
                            p: 0,
                            fontSize: '12px',
                            textDecoration: 'underline',
                          }}
                        >
                          Open {entry.subject} — {ticketById.get(entry.subject)?.title}
                        </Box>
                      </span>
                    </>
                  )}
                </Box>
              )}
            </Box>
          );
        })}
      </Box>

      {/* Comment box */}
      <Box
        sx={{
          px: 3,
          py: 1,
          borderTop: `1px solid ${tokens.border}`,
          display: 'flex',
          flexDirection: 'column',
          gap: 0.75,
          flexShrink: 0,
          bgcolor: tokens.panelBg,
        }}
      >
        {notice && (
          <Typography
            data-testid="board-notice"
            sx={{ fontSize: '12px', color: notice.error ? 'var(--prism-status-error-fg)' : 'var(--prism-status-ok-fg)' }}
          >
            {notice.text}
          </Typography>
        )}
        <Box sx={{ display: 'flex', alignItems: 'flex-end', gap: 1 }}>
          <label style={{ fontSize: 12, color: tokens.textMuted }}>
            Write to{' '}
            <select
className="prism-select"
              data-testid="board-comment-subject"
              aria-label="Where to post the comment"
              value={commentSubject}
              onChange={(e) => setCommentSubject(e.target.value)}
              style={selectSx(tokens)}
            >
              <option value="general">Everyone (general)</option>
              {milestones.map((m) => (
                <option key={m.id} value={`milestone:${m.id}`}>
                  Milestone {m.version}
                </option>
              ))}
              {tickets.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.id} — {t.title}
                </option>
              ))}
            </select>
          </label>
          <MarkdownField
            minLines={2}
            maxLines={8}
            placeholder="Leave a note for the agents working on this…"
            value={commentBody}
            onChange={setCommentBody}
            onSubmit={() => {
              if (!sending) void handleSend();
            }}
            testId="board-comment-input"
            ariaLabel="Comment"
          />
          <Button
            variant="contained"
            size="small"
            data-testid="board-comment-send"
            disabled={sending || !commentBody.trim()}
            endIcon={<SendOutlinedIcon sx={{ fontSize: 13 }} />}
            onClick={() => void handleSend()}
            sx={{ height: 30, flexShrink: 0 }}
          >
            {sending ? 'Sending…' : 'Post'}
          </Button>
        </Box>
      </Box>
    </Box>
  );
};
