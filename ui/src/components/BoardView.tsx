import { MarkdownView } from '../markdown/MarkdownView';
import { MarkdownField } from '../markdown/MarkdownField';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Box, Button, Typography, useTheme } from '@mui/material';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';
import ArrowForwardIcon from '@mui/icons-material/ArrowForward';
import { STATUS_VAR } from '../theme/tokens';
import { modelDisplayName, stepWords } from '../utils/words';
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
  planner: STATUS_VAR.usage.fg,
  implementer: STATUS_VAR.running.fg,
  qa: STATUS_VAR.needsYou.fg,
  e2e: STATUS_VAR.ok.fg,
  orchestrator: STATUS_VAR.waiting.fg,
  human: STATUS_VAR.running.fg,
};

const selectSx = (tokens: FacetTokens) => ({
  height: 28,
  fontSize: '13px',
  padding: '0 8px',
  borderRadius: '4px',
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
  const theme = useTheme();
  const [subjectFilter, setSubjectFilter] = useState(subjectRequest?.subject ?? 'all');
  useEffect(() => {
    if (subjectRequest) setSubjectFilter(subjectRequest.subject);
  }, [subjectRequest]);
  const [roleFilter, setRoleFilter] = useState('all');
  const [kindFilter, setKindFilter] = useState('all');
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  /** Entries whose Details are open; every entry starts with them closed. */
  const [factsOpen, setFactsOpen] = useState<Record<string, boolean>>({});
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

  const fieldLabelSx = { fontSize: '12px', color: tokens.textMuted, display: 'inline-flex', alignItems: 'center', gap: 0.75 } as const;

  return (
    <Box
      data-testid="view-board"
      sx={{ height: '100%', display: 'flex', flexDirection: 'column', overflow: 'hidden', bgcolor: tokens.contentBg }}
    >
      {/* Header: title, filters, count */}
      <Box
        sx={{
          px: 4,
          py: 2,
          display: 'flex',
          alignItems: 'center',
          gap: 2,
          flexWrap: 'wrap',
          borderBottom: `1px solid ${tokens.border}`,
          flexShrink: 0,
        }}
      >
        <Typography component="h2" sx={{ fontSize: '18px', fontWeight: 600, mr: 1 }}>
          Activity
        </Typography>
        <label style={fieldLabelSx as React.CSSProperties}>
          Ticket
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
        <label style={fieldLabelSx as React.CSSProperties}>
          Who
          <select
            className="prism-select"
            data-testid="board-filter-role"
            aria-label="Filter by who wrote it"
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
        <label style={fieldLabelSx as React.CSSProperties}>
          Kind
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
        <Typography data-testid="board-count" sx={{ fontSize: '12px', color: tokens.textMuted, ml: 'auto' }}>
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
        sx={{ flex: 1, minHeight: 0, overflowY: 'auto', px: 4, py: 3, display: 'flex', flexDirection: 'column', gap: 2 }}
      >
        {visible.length === 0 && (
          <EmptyState
            testId="board-empty"
            icon={entries.length === 0 ? <ForumOutlinedIcon /> : <FilterAltOffOutlinedIcon />}
            title={entries.length === 0 ? 'Nothing in Activity yet' : 'No entries match these filters'}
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
          const detailsOpen = factsOpen[entry.id] ?? false;
          const files = changedFiles(entry);
          const command = metaString(entry, 'command');
          const exitCode = entry.metadata?.exit_code;
          const outputTail = metaString(entry, 'output_tail');
          const outcome = metaString(entry, 'outcome');
          const ticket = ticketById.get(entry.subject);
          const failed =
            outcome === 'rejected' ||
            outcome === 'changes_requested' ||
            outcome === 'failed' ||
            (typeof exitCode === 'number' && exitCode !== 0);
          const modelName = entry.author_model ? modelDisplayName(entry.author_model) : null;
          const edge = failed ? STATUS_VAR.error.solid : GROUP_COLORS[group];
          return (
            <Box
              key={entry.id}
              data-testid={`board-entry-${entry.id}`}
              data-kind={entry.kind}
              data-subject={entry.subject}
              data-author={group}
              data-failed={failed ? 'true' : undefined}
              sx={{
                bgcolor: group === 'human' ? tokens.selectionBg : tokens.cardBg,
                border: `1px solid ${failed ? STATUS_VAR.error.border : tokens.border}`,
                borderLeft: `3px solid ${edge}`,
                borderRadius: 1.5,
                px: 3,
                py: 2,
                width: '100%',
                // Lines stay readable on wide and 4K windows.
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
                  flexWrap: 'wrap',
                  gap: 1,
                  width: '100%',
                  border: 'none',
                  bgcolor: 'transparent',
                  color: 'inherit',
                  fontFamily: 'inherit',
                  p: 0,
                  cursor: 'pointer',
                  textAlign: 'left',
                  fontSize: '13px',
                }}
              >
                {isOpen ? <ExpandMoreIcon sx={{ fontSize: 16 }} /> : <ChevronRightIcon sx={{ fontSize: 16 }} />}
                <strong style={{ color: GROUP_COLORS[group] }}>{authorLabel(entry.author_role)}</strong>
                {modelName && <span style={{ color: tokens.textMuted }}>{modelName}</span>}
                <span
                  data-testid={`board-entry-kind-${entry.id}`}
                  style={{
                    padding: '0 8px',
                    borderRadius: 999,
                    fontSize: 12,
                    background: failed ? STATUS_VAR.error.bg : tokens.chipBg,
                    color: failed ? STATUS_VAR.error.fg : tokens.textPrimary,
                    border: `1px solid ${failed ? STATUS_VAR.error.border : tokens.border}`,
                  }}
                >
                  {kindLabel(entry.kind)}
                  {outcome ? ` · ${outcome.replace(/_/g, ' ')}` : ''}
                </span>
                <span style={{ fontWeight: 600 }}>{subjectLabel(entry.subject)}</span>
                <span style={{ color: tokens.textMuted, marginLeft: 'auto', flexShrink: 0, fontSize: 12 }}>
                  {formatClock(entry.timestamp_epoch_secs)}
                </span>
              </Box>
              <Typography
                component="div"
                sx={{
                  fontSize: '13px',
                  mt: 1,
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
                  sx={{ mt: 1, display: 'flex', flexWrap: 'wrap', gap: 1, alignItems: 'center' }}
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

              <Box sx={{ mt: 1.5, display: 'flex', alignItems: 'center', gap: 2 }}>
                <Box
                  component="button"
                  type="button"
                  data-testid={`board-entry-details-toggle-${entry.id}`}
                  aria-expanded={detailsOpen}
                  aria-controls={`board-entry-details-${entry.id}`}
                  onClick={() => setFactsOpen((prev) => ({ ...prev, [entry.id]: !detailsOpen }))}
                  sx={{
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 0.5,
                    border: 'none',
                    bgcolor: 'transparent',
                    color: tokens.textMuted,
                    fontFamily: 'inherit',
                    p: 0,
                    cursor: 'pointer',
                    fontSize: '12px',
                    '&:hover': { color: tokens.textPrimary },
                  }}
                >
                  {detailsOpen ? <ExpandMoreIcon sx={{ fontSize: 16 }} /> : <ChevronRightIcon sx={{ fontSize: 16 }} />}
                  Details
                </Box>
                {ticket && (
                  <Box
                    component="button"
                    type="button"
                    data-testid={`board-entry-open-ticket-${entry.id}`}
                    aria-label={`Open ticket ${entry.subject}: ${ticket.title}`}
                    title={`${entry.subject} — ${ticket.title}`}
                    onClick={() => onSelectTicket(entry.subject)}
                    sx={{
                      ml: 'auto',
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 0.5,
                      border: 'none',
                      bgcolor: 'transparent',
                      color: tokens.focusRing,
                      fontFamily: 'inherit',
                      p: 0,
                      cursor: 'pointer',
                      fontSize: '12px',
                      fontWeight: 600,
                      '&:hover': { textDecoration: 'underline' },
                    }}
                  >
                    Open ticket {entry.subject}
                    <ArrowForwardIcon sx={{ fontSize: 14 }} />
                  </Box>
                )}
              </Box>
              {detailsOpen && (
                <Box
                  id={`board-entry-details-${entry.id}`}
                  data-testid={`board-entry-details-${entry.id}`}
                  sx={{
                    mt: 1,
                    pt: 1.5,
                    borderTop: `1px solid ${tokens.border}`,
                    display: 'grid',
                    gridTemplateColumns: '130px 1fr',
                    rowGap: 0.75,
                    columnGap: 2,
                    fontSize: '12px',
                  }}
                >
                  <span style={{ color: tokens.textMuted }}>Model</span>
                  <span data-testid={`board-entry-model-${entry.id}`}>
                    {entry.author_model
                      ? `${modelName} (${entry.author_model})`
                      : group === 'human'
                        ? 'a person'
                        : 'not recorded'}
                  </span>
                  <span style={{ color: tokens.textMuted }}>Step</span>
                  <span data-testid={`board-entry-step-${entry.id}`}>{entry.state_id ? stepWords(entry.state_id) : '—'}</span>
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
                      <Box component="span" data-testid={`board-entry-files-${entry.id}`} sx={{ fontFamily: theme.prism.font.mono, whiteSpace: 'pre-line' }}>
                        {files.join('\n')}
                      </Box>
                    </>
                  )}
                  {command && (
                    <>
                      <span style={{ color: tokens.textMuted }}>Check command</span>
                      <Box component="span" data-testid={`board-entry-command-${entry.id}`} sx={{ fontFamily: theme.prism.font.mono }}>
                        {command}
                        {typeof exitCode === 'number' ? ` (exit ${exitCode})` : ''}
                      </Box>
                    </>
                  )}
                  {outputTail && (
                    <>
                      <span style={{ color: tokens.textMuted }}>End of the output</span>
                      <Box
                        component="pre"
                        data-testid={`board-entry-output-${entry.id}`}
                        sx={{
                          m: 0,
                          p: 1,
                          maxHeight: 160,
                          overflow: 'auto',
                          bgcolor: tokens.contentBg,
                          border: `1px solid ${tokens.border}`,
                          borderRadius: 0.5,
                          fontFamily: theme.prism.font.mono,
                          fontSize: '12px',
                          whiteSpace: 'pre-wrap',
                        }}
                      >
                        {outputTail}
                      </Box>
                    </>
                  )}
                </Box>
              )}
            </Box>
          );
        })}
      </Box>

      {/* Note composer */}
      <Box
        sx={{
          px: 4,
          py: 2,
          borderTop: `1px solid ${tokens.border}`,
          display: 'flex',
          flexDirection: 'column',
          gap: 1,
          flexShrink: 0,
          bgcolor: tokens.panelBg,
        }}
      >
        {notice && (
          <Typography
            data-testid="board-notice"
            role={notice.error ? 'alert' : 'status'}
            sx={{ fontSize: '12px', color: notice.error ? STATUS_VAR.error.fg : STATUS_VAR.ok.fg }}
          >
            {notice.text}
          </Typography>
        )}
        <Box sx={{ display: 'flex', alignItems: 'flex-end', gap: 1.5 }}>
          <label style={fieldLabelSx as React.CSSProperties}>
            About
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
            endIcon={<SendOutlinedIcon sx={{ fontSize: 14 }} />}
            onClick={() => void handleSend()}
            sx={{ height: 32, flexShrink: 0 }}
          >
            {sending ? 'Sending…' : 'Post'}
          </Button>
        </Box>
      </Box>
    </Box>
  );
};
