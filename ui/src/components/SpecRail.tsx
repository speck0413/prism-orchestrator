// The rail beside the specification (design spec H1 row 1, batch M7): "On this page" (the document's headings),
// "In the plan" (milestones with their real-app check, tickets with their state) and "About this plan"
// (project id, domain profile, layers). It holds what the plan-drawn Specification page used to show.
import React from 'react';
import { Box, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import RadioButtonUncheckedIcon from '@mui/icons-material/RadioButtonUnchecked';
import AutorenewIcon from '@mui/icons-material/Autorenew';
import FactCheckOutlinedIcon from '@mui/icons-material/FactCheckOutlined';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import BlockIcon from '@mui/icons-material/Block';
import PanToolOutlinedIcon from '@mui/icons-material/PanToolOutlined';
import FlagOutlinedIcon from '@mui/icons-material/FlagOutlined';
import type { SvgIconComponent } from '@mui/icons-material';
import type { TicketDag, TicketStatus } from '../types/prism';
import { jumpToHeading, useOutline } from '../editor/outline';

export const RAIL_COLLAPSE_PX = 1000;

const STATUS: Record<TicketStatus, { icon: SvgIconComponent; label: string; tone: 'ok' | 'running' | 'needsYou' | 'error' | 'waiting' }> = {
  queued: { icon: RadioButtonUncheckedIcon, label: 'Waiting to start', tone: 'waiting' },
  in_progress: { icon: AutorenewIcon, label: 'In progress', tone: 'running' },
  in_qa: { icon: FactCheckOutlinedIcon, label: 'Being checked', tone: 'running' },
  verified: { icon: CheckCircleOutlineIcon, label: 'Done and checked', tone: 'ok' },
  blocked: { icon: ErrorOutlineIcon, label: 'Stuck', tone: 'error' },
  awaiting_human: { icon: PanToolOutlinedIcon, label: 'Needs you', tone: 'needsYou' },
  superseded: { icon: BlockIcon, label: 'Replaced', tone: 'waiting' },
};

const heading = (t: Theme) => ({
  fontSize: '12px',
  fontWeight: 600,
  letterSpacing: '0.04em',
  textTransform: 'uppercase' as const,
  color: t.prism.text.secondary,
  px: 3,
  pt: 3,
  pb: 1,
});

const rowSx = (selected: boolean, current = false) => (t: Theme) => ({
  display: 'flex',
  alignItems: 'center',
  gap: 2,
  width: '100%',
  minHeight: 28,
  px: 3,
  py: 0.5,
  border: 'none',
  borderLeft: `2px solid ${selected || current ? t.prism.accent.fg : 'transparent'}`,
  backgroundColor: selected ? t.prism.action.selected : 'transparent',
  color: current ? t.prism.accent.fg : t.prism.text.primary,
  fontFamily: 'inherit',
  fontSize: '12px',
  fontWeight: current ? 600 : 400,
  textAlign: 'left' as const,
  cursor: 'pointer',
  '&:hover': { backgroundColor: selected ? t.prism.action.selected : t.prism.action.hover },
});

interface SpecRailProps {
  /** The specification's path: only its headings are listed. */
  specPath: string;
  dag: TicketDag;
  selectedTicketId: string | null;
  onSelectTicket: (ticketId: string) => void;
}

export const SpecRail: React.FC<SpecRailProps> = ({ specPath, dag, selectedTicketId, onSelectTicket }) => {
  const outline = useOutline();
  const items = outline.path === specPath ? outline.items : [];
  const current = outline.path === specPath ? outline.current : -1;
  const minLevel = items.reduce((m, i) => Math.min(m, i.level), 6);
  return (
    <Box
      component="aside"
      data-testid="spec-rail"
      aria-label="About this specification"
      sx={(t: Theme) => ({
        width: 280,
        flex: 'none',
        overflowY: 'auto',
        borderLeft: `1px solid ${t.prism.border.hairline}`,
        backgroundColor: t.palette.background.paper,
        paddingBottom: 3,
        [`@media (max-width: ${RAIL_COLLAPSE_PX - 0.02}px)`]: { display: 'none' },
      })}
    >
      <Typography component="h3" sx={heading}>
        On this page
      </Typography>
      <Box component="nav" data-testid="spec-outline" aria-label="On this page">
        {items.length === 0 && (
          <Typography sx={{ px: 3, py: 1, fontSize: '12px', color: 'text.secondary' }}>No headings yet</Typography>
        )}
        {items.map((item, i) => (
          <Box
            key={`${i}-${item.from}`}
            component="button"
            type="button"
            data-testid={`spec-outline-item-${i}`}
            data-level={item.level}
            data-current={i === current ? 'true' : 'false'}
            aria-current={i === current ? 'location' : undefined}
            onClick={() => jumpToHeading(i)}
            sx={(t: Theme) => ({ ...rowSx(false, i === current)(t), pl: 3 + (item.level - minLevel) * 3 })}
          >
            <span>{item.text}</span>
          </Box>
        ))}
      </Box>

      <Typography component="h3" sx={heading}>
        In the plan
      </Typography>
      <Box data-testid="spec-plan">
        {dag.milestones.map((m) => {
          const passed = m.vision_e2e_passed;
          return (
            <Box key={m.id} data-testid={`spec-milestone-${m.id}`} data-check={passed ? 'passed' : 'pending'} sx={{ px: 3, py: 1 }}>
              <Box sx={{ display: 'flex', alignItems: 'center', gap: 2 }}>
                <FlagOutlinedIcon sx={(t: Theme) => ({ fontSize: 14, color: passed ? t.prism.status.ok.fg : t.prism.text.secondary })} />
                <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
                  {m.version} — {m.label}
                </Typography>
              </Box>
              <Typography data-testid={`spec-milestone-check-${m.id}`} sx={{ fontSize: '12px', color: 'text.secondary', pl: 5 }}>
                Real-app check: {passed ? `Passed (${m.stable_git_tag ?? 'tagged'})` : 'Pending'}
              </Typography>
              <Typography sx={{ fontSize: '12px', color: 'text.secondary', pl: 5 }}>
                Required tickets: {m.required_tickets.join(', ')}
              </Typography>
            </Box>
          );
        })}
        {dag.tickets.map((tk) => {
          const st = STATUS[tk.status] ?? STATUS.queued;
          const Icon = st.icon;
          return (
            <Box
              key={tk.id}
              component="button"
              type="button"
              data-testid={`spec-ticket-${tk.id}`}
              data-status={tk.status}
              aria-pressed={selectedTicketId === tk.id}
              title={`${tk.id}: ${tk.title} (${st.label})`}
              onClick={() => onSelectTicket(tk.id)}
              sx={rowSx(selectedTicketId === tk.id)}
            >
              <Icon aria-label={st.label} sx={(t: Theme) => ({ fontSize: 14, flex: 'none', color: t.prism.status[st.tone].fg })} />
              <Box component="span" sx={{ minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                {tk.id}: {tk.title}
              </Box>
            </Box>
          );
        })}
      </Box>

      <Box
        component="details"
        data-testid="spec-about"
        sx={(t: Theme) => ({ mt: 3, borderTop: `1px solid ${t.prism.border.hairline}`, px: 3, pt: 2 })}
      >
        <Box component="summary" data-testid="spec-about-toggle" sx={{ cursor: 'pointer', fontSize: '12px', fontWeight: 600 }}>
          About this plan
        </Box>
        <Box sx={{ mt: 1.5, fontSize: '12px', color: 'text.secondary', display: 'grid', gap: 1 }}>
          <div data-testid="spec-fact-id">Project ID: {dag.project_id}</div>
          <div data-testid="spec-fact-domain">Domain profile: {dag.domain_profile ?? 'ui_ux_app'}</div>
          <div data-testid="spec-fact-outputs">Output layer(s): {dag.output_layers.join(', ')}</div>
          <div data-testid="spec-fact-layers">Layers: {dag.architectural_layers.join(' → ')}</div>
          <div data-testid="spec-fact-note">
            Every vertical slice must traverse only the layers it needs and end in a user-verifiable output layer ({dag.output_layers.join(', ')}).
          </div>
        </Box>
      </Box>
    </Box>
  );
};
