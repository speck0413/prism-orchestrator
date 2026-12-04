import React, { useMemo } from 'react';
import { Box, Typography } from '@mui/material';
import FlagOutlinedIcon from '@mui/icons-material/FlagOutlined';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import PlayCircleOutlineIcon from '@mui/icons-material/PlayCircleOutline';
import type { FacetTokens } from '../theme/facetTheme';
import { STATUS_VAR } from '../theme/tokens';
import type { ReleaseMilestone, Ticket } from '../types/prism';
import { EmptyState } from './common/EmptyState';
import TimelineOutlinedIcon from '@mui/icons-material/TimelineOutlined';

interface GanttViewProps {
  tokens: FacetTokens;
  tickets: Ticket[];
  /** The suggested action of the empty state (a plan with no tickets). */
  onBackToBoard?: () => void;
  waves: string[][];
  milestones: ReleaseMilestone[];
  selectedTicketId: string | null;
  onSelectTicket: (ticketId: string) => void;
  onWatchReview: (milestone: ReleaseMilestone) => void;
}

interface NodeRect {
  id: string;
  waveIdx: number;
  rowIdx: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

interface OrthogonalEdge {
  key: string;
  fromId: string;
  toId: string;
  pathD: string;
  arrowPoints: string;
}

const COL_WIDTH = 228;
const CARD_WIDTH = 176;
const CARD_HEIGHT = 60;
const ROW_GAP = 24;
const TOP_PADDING = 44;
const LEFT_PADDING = 20;

const STATUS_COLOR: Record<Ticket['status'], string> = {
  verified: STATUS_VAR.ok.solid,
  in_qa: STATUS_VAR.needsYou.solid,
  in_progress: STATUS_VAR.running.solid,
  queued: STATUS_VAR.waiting.solid,
  blocked: STATUS_VAR.error.solid,
  awaiting_human: STATUS_VAR.needsYou.solid,
  superseded: STATUS_VAR.waiting.border,
};

export const GanttView: React.FC<GanttViewProps> = ({
  tokens,
  tickets,
  waves,
  milestones,
  selectedTicketId,
  onSelectTicket,
  onWatchReview,
  onBackToBoard,
}) => {
  const ticketById = useMemo(
    () => new Map(tickets.map((t) => [t.id, t])),
    [tickets],
  );

  const { rects, edges, canvasWidth, canvasHeight } = useMemo(() => {
    const rectMap = new Map<string, NodeRect>();
    let maxRows = 1;

    waves.forEach((waveIds, waveIdx) => {
      maxRows = Math.max(maxRows, waveIds.length);
      waveIds.forEach((id, rowIdx) => {
        const x = LEFT_PADDING + waveIdx * COL_WIDTH;
        const y = TOP_PADDING + rowIdx * (CARD_HEIGHT + ROW_GAP);
        rectMap.set(id, {
          id,
          waveIdx,
          rowIdx,
          x,
          y,
          width: CARD_WIDTH,
          height: CARD_HEIGHT,
        });
      });
    });

    const computedEdges: OrthogonalEdge[] = [];
    tickets.forEach((ticket) => {
      const toRect = rectMap.get(ticket.id);
      if (!toRect) return;

      ticket.depends_on.forEach((depId, depIdx) => {
        const fromRect = rectMap.get(depId);
        if (!fromRect) return;

        const startX = fromRect.x + fromRect.width;
        const startY = fromRect.y + fromRect.height / 2;
        const endX = toRect.x;
        const endY = toRect.y + toRect.height / 2;

        // Strictly 90-degree orthogonal elbow connectors (M, H, V only — zero diagonal lines).
        let pathD: string;
        if (Math.abs(startY - endY) < 0.5) {
          pathD = `M ${startX} ${startY} H ${endX}`;
        } else {
          const laneOffset = ((depIdx % 3) - 1) * 6;
          const midX = Math.round(startX + (endX - startX) / 2 + laneOffset);
          pathD = `M ${startX} ${startY} H ${midX} V ${endY} H ${endX}`;
        }

        const arrowPoints = `${endX - 6},${endY - 4} ${endX},${endY} ${endX - 6},${endY + 4}`;
        computedEdges.push({
          key: `${depId}->${ticket.id}`,
          fromId: depId,
          toId: ticket.id,
          pathD,
          arrowPoints,
        });
      });
    });

    const width = Math.max(760, LEFT_PADDING * 2 + waves.length * COL_WIDTH);
    const height = Math.max(
      280,
      TOP_PADDING + maxRows * (CARD_HEIGHT + ROW_GAP) + 24,
    );

    return {
      rects: Array.from(rectMap.values()),
      edges: computedEdges,
      canvasWidth: width,
      canvasHeight: height,
    };
  }, [tickets, waves]);

  if (tickets.length === 0) {
    return (
      <Box data-testid="view-gantt" sx={{ height: '100%', display: 'flex', flexDirection: 'column' }}>
        <EmptyState
          testId="timeline-empty"
          icon={<TimelineOutlinedIcon />}
          title="There is nothing to draw yet"
          sentence="The timeline shows the order of the work once the plan has tickets."
          primary={onBackToBoard ? { label: 'Back to the board', onClick: onBackToBoard } : undefined}
        />
      </Box>
    );
  }

  return (
    <Box
      data-testid="view-gantt"
      sx={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
        p: 4,
        gap: 3,
      }}
    >
      {/* Header + Release Milestones strip */}
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          flexWrap: 'wrap',
          gap: 1.5,
          flexShrink: 0,
        }}
      >
        <Box>
          <Typography component="h2" sx={{ fontSize: '18px', fontWeight: 600 }}>
            Timeline
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Tickets in the order they can be built; an arrow means the ticket waits for the one it leaves.
          </Typography>
        </Box>

        <Box
          data-testid="gantt-milestones"
          sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}
        >
          {milestones.map((m) => (
            <Box
              key={m.id}
              data-testid={`gantt-milestone-${m.id}`}
              sx={{
                height: 24,
                px: 1.5,
                display: 'inline-flex',
                alignItems: 'center',
                gap: 1,
                borderRadius: 999,
                border: `1px solid ${
                  m.vision_e2e_passed ? STATUS_VAR.ok.border : tokens.border
                }`,
                bgcolor: tokens.panelBg,
                fontSize: '12px',
              }}
            >
              {m.vision_e2e_passed ? (
                <CheckCircleOutlineIcon sx={{ fontSize: 13, color: STATUS_VAR.ok.fg }} />
              ) : (
                <FlagOutlinedIcon sx={{ fontSize: 13, color: tokens.accent }} />
              )}
              <span style={{ fontWeight: 600 }}>{m.version}</span>
              <span>{m.label}</span>
              {m.stable_git_tag && (
                <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                  ({m.stable_git_tag})
                </Typography>
              )}
              {m.vision_e2e_passed && m.standup_review_artifact && (
                <Box
                  component="button"
                  type="button"
                  data-testid={`gantt-watch-review-${m.id}`}
                  onClick={() => onWatchReview(m)}
                  sx={{
                    height: 20,
                    px: 1,
                    ml: 0.5,
                    display: 'inline-flex',
                    alignItems: 'center',
                    gap: 0.5,
                    borderRadius: 1,
                    border: `1px solid ${tokens.accent}`,
                    bgcolor: 'transparent',
                    color: tokens.focusRing,
                    cursor: 'pointer',
                    fontSize: '12px',
                    fontWeight: 600,
                    lineHeight: 1,
                    '&:hover': {
                      bgcolor: tokens.selectionBg,
                      color: tokens.selectionFg,
                    },
                  }}
                >
                  <PlayCircleOutlineIcon sx={{ fontSize: 13 }} />
                  <span>Watch stand-up review</span>
                </Box>
              )}
            </Box>
          ))}
        </Box>
      </Box>

      {/* Scrollable Timeline Canvas with Orthogonal SVG Connectors */}
      <Box
        sx={{
          flex: 1,
          minHeight: 0,
          overflow: 'auto',
          border: `1px solid ${tokens.border}`,
          borderRadius: 1.5,
          bgcolor: tokens.panelBg,
        }}
      >
        <Box
          sx={{
            position: 'relative',
            width: canvasWidth,
            height: canvasHeight,
          }}
        >
          {/* Round column headers & guide lines */}
          {waves.map((_, waveIdx) => (
            <Box
              key={waveIdx}
              data-testid={`gantt-wave-${waveIdx}`}
              sx={{
                position: 'absolute',
                top: 0,
                left: LEFT_PADDING + waveIdx * COL_WIDTH - 8,
                width: COL_WIDTH,
                height: '100%',
                borderRight: `1px dashed ${tokens.border}`,
                pointerEvents: 'none',
              }}
            >
              <Typography
                sx={{
                  px: 1.5,
                  py: 1.5,
                  fontSize: '12px',
                  fontWeight: 600,
                  color: tokens.textMuted,
                }}
              >
                Round {waveIdx + 1}
              </Typography>
            </Box>
          ))}

          {/* Orthogonal 90-degree Elbow Connectors Layer */}
          <svg
            data-testid="gantt-connectors-svg"
            width={canvasWidth}
            height={canvasHeight}
            style={{
              position: 'absolute',
              top: 0,
              left: 0,
              pointerEvents: 'none',
            }}
          >
            {edges.map((edge) => {
              const highlighted =
                selectedTicketId === edge.fromId ||
                selectedTicketId === edge.toId;
              const stroke = highlighted ? tokens.focusRing : tokens.textMuted;
              return (
                <g key={edge.key}>
                  <path
                    data-testid="gantt-connector-path"
                    data-from={edge.fromId}
                    data-to={edge.toId}
                    d={edge.pathD}
                    fill="none"
                    stroke={stroke}
                    strokeWidth={highlighted ? 2 : 1.5}
                    strokeLinejoin="miter"
                  />
                  <polygon points={edge.arrowPoints} fill={stroke} />
                </g>
              );
            })}
          </svg>

          {/* Ticket Bars */}
          {rects.map((rect) => {
            const ticket = ticketById.get(rect.id);
            if (!ticket) return null;
            const isSelected = selectedTicketId === ticket.id;

            return (
              <Box
                key={ticket.id}
                role="button"
                tabIndex={0}
                data-testid={`gantt-ticket-${ticket.id}`}
                onClick={() => onSelectTicket(ticket.id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    onSelectTicket(ticket.id);
                  }
                }}
                sx={{
                  position: 'absolute',
                  left: rect.x,
                  top: rect.y,
                  width: rect.width,
                  height: rect.height,
                  px: 1.5,
                  py: 1,
                  borderRadius: 1.5,
                  border: `1px solid ${
                    isSelected ? tokens.focusRing : tokens.border
                  }`,
                  borderLeft: `3px solid ${STATUS_COLOR[ticket.status]}`,
                  bgcolor: isSelected ? tokens.selectionBg : tokens.contentBg,
                  color: isSelected ? tokens.selectionFg : tokens.textPrimary,
                  cursor: 'pointer',
                  display: 'flex',
                  flexDirection: 'column',
                  justifyContent: 'space-between',
                  overflow: 'hidden',
                  '&:hover': {
                    borderColor: tokens.accent,
                  },
                }}
              >
                <Box
                  sx={{
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                  }}
                >
                  <Typography
                    sx={{
                      fontSize: '12px',
                      fontWeight: 700,
                      color: isSelected ? tokens.selectionFg : tokens.focusRing,
                    }}
                  >
                    {ticket.id}
                  </Typography>
                  <Typography
                    sx={{
                      fontSize: '12px',
                      color: isSelected ? tokens.selectionFg : tokens.textMuted,
                    }}
                  >
                    {ticket.model_assignment.model}
                  </Typography>
                </Box>
                <Typography
                  sx={{
                    fontSize: '12px',
                    whiteSpace: 'nowrap',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    color: 'inherit',
                  }}
                >
                  {ticket.title}
                </Typography>
              </Box>
            );
          })}
        </Box>
      </Box>
    </Box>
  );
};
