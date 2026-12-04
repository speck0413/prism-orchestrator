import React from 'react';
import { Box, Typography } from '@mui/material';
import CheckIcon from '@mui/icons-material/Check';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import FlagOutlinedIcon from '@mui/icons-material/FlagOutlined';
import PlayCircleOutlineIcon from '@mui/icons-material/PlayCircleOutline';
import type { FacetTokens } from '../theme/facetTheme';
import type { ReleaseMilestone, TicketDag } from '../types/prism';
import { EmptyState } from './common/EmptyState';
import GridOnOutlinedIcon from '@mui/icons-material/GridOnOutlined';

interface MatrixViewProps {
  tokens: FacetTokens;
  dag: TicketDag;
  waves: string[][];
  selectedTicketId: string | null;
  onSelectTicket: (ticketId: string) => void;
  onWatchReview: (milestone: ReleaseMilestone) => void;
  /** The suggested action of the empty state (a plan with no tickets). */
  onBackToBoard?: () => void;
}

export const MatrixView: React.FC<MatrixViewProps> = ({
  tokens,
  dag,
  waves,
  selectedTicketId,
  onSelectTicket,
  onWatchReview,
  onBackToBoard,
}) => {
  if (dag.tickets.length === 0) {
    return (
      <Box data-testid="view-matrix" sx={{ height: '100%', display: 'flex', flexDirection: 'column' }}>
        <EmptyState
          testId="coverage-empty"
          icon={<GridOnOutlinedIcon />}
          title="There is nothing to cover yet"
          sentence="Coverage shows which parts of the product each ticket touches, once the plan has tickets."
          primary={onBackToBoard ? { label: 'Back to the board', onClick: onBackToBoard } : undefined}
        />
      </Box>
    );
  }
  const waveByTicket = new Map<string, number>();
  waves.forEach((ids, idx) => {
    ids.forEach((id) => waveByTicket.set(id, idx));
  });
  const outputLayerSet = new Set(dag.output_layers);

  return (
    <Box
      data-testid="view-matrix"
      sx={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
        p: 3,
        gap: 2,
      }}
    >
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
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}>
          <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
            Vertical Slices &amp; Separation of Concerns Matrix
          </Typography>
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
            Highlighted cells show layers impacted per slice; every slice reaches an Output layer
          </Typography>
        </Box>

        {dag.milestones.length > 0 && (
          <Box
            data-testid="matrix-milestones"
            sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}
          >
            {dag.milestones.map((m) => (
              <Box
                key={m.id}
                data-testid={`matrix-milestone-${m.id}`}
                sx={{
                  height: 24,
                  px: 1.25,
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: 0.75,
                  borderRadius: '3px',
                  border: `1px solid ${
                    m.vision_e2e_passed ? 'var(--prism-status-ok-fg)' : tokens.border
                  }`,
                  bgcolor: tokens.panelBg,
                  fontSize: '12px',
                }}
              >
                {m.vision_e2e_passed ? (
                  <CheckCircleOutlineIcon sx={{ fontSize: 13, color: 'var(--prism-status-ok-fg)' }} />
                ) : (
                  <FlagOutlinedIcon sx={{ fontSize: 13, color: tokens.accent }} />
                )}
                <span style={{ fontWeight: 600 }}>{m.version}</span>
                <span>{m.label}</span>
                {m.vision_e2e_passed && m.standup_review_artifact && (
                  <Box
                    component="button"
                    type="button"
                    data-testid={`matrix-watch-review-${m.id}`}
                    onClick={() => onWatchReview(m)}
                    sx={{
                      height: 20,
                      px: 1,
                      ml: 0.25,
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: 0.5,
                      borderRadius: '2px',
                      border: `1px solid ${tokens.accent}`,
                      bgcolor: 'transparent',
                      color: tokens.accent,
                      cursor: 'pointer',
                      fontSize: '12px',
                      fontWeight: 600,
                      lineHeight: 1,
                      '&:hover': {
                        bgcolor: tokens.accent,
                        color: tokens.statusBarFg,
                      },
                    }}
                  >
                    <PlayCircleOutlineIcon sx={{ fontSize: 13 }} />
                    <span>Watch Stand-Up Review</span>
                  </Box>
                )}
              </Box>
            ))}
          </Box>
        )}
      </Box>

      <Box
        sx={{
          flex: 1,
          minHeight: 0,
          overflow: 'auto',
          border: `1px solid ${tokens.border}`,
          borderRadius: '3px',
          bgcolor: tokens.panelBg,
        }}
      >
        <table
          data-testid="vertical-slices-table"
          style={{
            width: '100%',
            borderCollapse: 'collapse',
            fontSize: '12px',
          }}
        >
          <thead>
            <tr>
              <th
                style={{
                  textAlign: 'left',
                  padding: '8px 12px',
                  borderBottom: `1px solid ${tokens.border}`,
                  borderRight: `1px solid ${tokens.border}`,
                  background: tokens.panelBg,
                  color: tokens.textPrimary,
                  minWidth: 240,
                }}
              >
                Vertical Slice Ticket
              </th>
              <th
                style={{
                  textAlign: 'center',
                  padding: '8px 8px',
                  borderBottom: `1px solid ${tokens.border}`,
                  borderRight: `1px solid ${tokens.border}`,
                  background: tokens.panelBg,
                  color: tokens.textMuted,
                  width: 72,
                }}
              >
                Wave
              </th>
              {dag.architectural_layers.map((layer) => {
                const isOutput = outputLayerSet.has(layer);
                return (
                  <th
                    key={layer}
                    data-testid={`matrix-layer-header-${layer}`}
                    style={{
                      textAlign: 'center',
                      padding: '8px 10px',
                      borderBottom: `1px solid ${tokens.border}`,
                      borderRight: `1px solid ${tokens.border}`,
                      background: tokens.panelBg,
                      color: tokens.textPrimary,
                      fontWeight: 600,
                    }}
                  >
                    <div>{layer}</div>
                    {isOutput && (
                      <div
                        style={{
                          fontSize: '12px',
                          color: tokens.accent,
                          fontWeight: 500,
                        }}
                      >
                        Output layer
                      </div>
                    )}
                  </th>
                );
              })}
            </tr>
          </thead>

          <tbody>
            {dag.tickets.map((ticket) => {
              const isSelected = selectedTicketId === ticket.id;
              const impactedSet = new Set(ticket.layers_impacted);
              const waveIdx = waveByTicket.get(ticket.id) ?? 0;

              return (
                <tr
                  key={ticket.id}
                  data-testid={`matrix-row-${ticket.id}`}
                  onClick={() => onSelectTicket(ticket.id)}
                  style={{
                    cursor: 'pointer',
                    background: isSelected ? tokens.selectionBg : tokens.contentBg,
                    color: isSelected ? tokens.selectionFg : tokens.textPrimary,
                  }}
                >
                  <td
                    style={{
                      padding: '6px 12px',
                      borderBottom: `1px solid ${tokens.border}`,
                      borderRight: `1px solid ${tokens.border}`,
                    }}
                  >
                    <span style={{ fontWeight: 700, marginRight: 8 }}>
                      {ticket.id}
                    </span>
                    <span>{ticket.title}</span>
                  </td>
                  <td
                    style={{
                      textAlign: 'center',
                      padding: '6px 8px',
                      borderBottom: `1px solid ${tokens.border}`,
                      borderRight: `1px solid ${tokens.border}`,
                      color: isSelected ? tokens.selectionFg : tokens.textMuted,
                    }}
                  >
                    W{waveIdx}
                  </td>
                  {dag.architectural_layers.map((layer) => {
                    const impacted = impactedSet.has(layer);
                    return (
                      <td
                        key={layer}
                        data-testid={`matrix-cell-${ticket.id}-${layer}`}
                        data-impacted={impacted ? 'true' : 'false'}
                        style={{
                          textAlign: 'center',
                          padding: '6px 8px',
                          borderBottom: `1px solid ${tokens.border}`,
                          borderRight: `1px solid ${tokens.border}`,
                          background: impacted
                            ? tokens.impactedCellBg
                            : 'transparent',
                        }}
                      >
                        {impacted ? (
                          <Box
                            sx={{
                              display: 'inline-flex',
                              alignItems: 'center',
                              justifyContent: 'center',
                              gap: 0.5,
                              px: 1,
                              height: 20,
                              borderRadius: '2px',
                              border: `1px solid ${tokens.impactedCellBorder}`,
                              color: tokens.textPrimary,
                              fontWeight: 600,
                            }}
                          >
                            <CheckIcon sx={{ fontSize: 13 }} />
                            <span>Impacted</span>
                          </Box>
                        ) : (
                          <span style={{ color: tokens.textMuted }}>—</span>
                        )}
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </Box>
    </Box>
  );
};
