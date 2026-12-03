import React from 'react';
import { Box, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { TicketDag } from '../types/prism';
import { MarkdownView } from '../markdown/MarkdownView';

interface PrdViewProps {
  tokens: FacetTokens;
  dag: TicketDag;
  onSelectTicket: (ticketId: string) => void;
}

export const PrdView: React.FC<PrdViewProps> = ({
  tokens,
  dag,
  onSelectTicket,
}) => {
  return (
    <Box
      data-testid="view-prd"
      sx={{
        height: '100%',
        overflowY: 'auto',
        p: 4,
        maxWidth: 880,
      }}
    >
      <Typography sx={{ fontSize: '16px', fontWeight: 700, mb: 1 }}>
        PRD — {dag.project_name}
      </Typography>
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mb: 3 }}>
        Project ID: {dag.project_id} · Domain profile: {dag.domain_profile ?? 'ui_ux_app'} · Output layer(s): {dag.output_layers.join(', ')}
      </Typography>

      <Box
        sx={{
          p: 2.5,
          mb: 3,
          bgcolor: tokens.panelBg,
          border: `1px solid ${tokens.border}`,
          borderRadius: '3px',
        }}
      >
        <Typography sx={{ fontSize: '13px', fontWeight: 600, mb: 1 }}>
          Architectural separation of concerns
        </Typography>
        <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
          Every vertical slice must traverse only the layers it needs and terminate in a user-verifiable output layer ({dag.output_layers.join(', ')}). Layers: {dag.architectural_layers.join(' → ')}.
        </Typography>
      </Box>

      <Typography sx={{ fontSize: '13px', fontWeight: 600, mb: 1.5 }}>
        User-usable release milestones
      </Typography>
      <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1.5, mb: 3 }}>
        {dag.milestones.map((m) => (
          <Box
            key={m.id}
            sx={{
              p: 2,
              bgcolor: tokens.panelBg,
              border: `1px solid ${tokens.border}`,
              borderRadius: '3px',
            }}
          >
            <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
              {m.version} — {m.label}
            </Typography>
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
              Required slices: {m.required_tickets.join(', ')} · Vision E2E:{' '}
              {m.vision_e2e_passed ? `Passed (${m.stable_git_tag ?? 'tagged'})` : 'Pending'}
            </Typography>
          </Box>
        ))}
      </Box>

      <Typography sx={{ fontSize: '13px', fontWeight: 600, mb: 1.5 }}>
        Vertical slice inventory
      </Typography>
      <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
        {dag.tickets.map((t) => (
          <Box
            key={t.id}
            role="button"
            tabIndex={0}
            onClick={() => onSelectTicket(t.id)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                onSelectTicket(t.id);
              }
            }}
            sx={{
              p: 2,
              bgcolor: tokens.panelBg,
              border: `1px solid ${tokens.border}`,
              borderRadius: '3px',
              cursor: 'pointer',
              '&:hover': { borderColor: tokens.accent },
            }}
          >
            <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
              {t.id}: {t.title}
            </Typography>
            <Box sx={{ mt: 0.5 }}>
              <MarkdownView source={t.description} compact testId={`prd-description-${t.id}`} />
            </Box>
          </Box>
        ))}
      </Box>
    </Box>
  );
};
