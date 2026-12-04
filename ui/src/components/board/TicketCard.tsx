import { MarkdownView } from '../../markdown/MarkdownView';
import React from 'react';
import { Box, Tooltip, Typography } from '@mui/material';
import { keyframes } from '@mui/material/styles';
import type { Theme } from '@mui/material/styles';
import PersonOutlineIcon from '@mui/icons-material/PersonOutline';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import ScheduleOutlinedIcon from '@mui/icons-material/ScheduleOutlined';
import PauseCircleOutlineIcon from '@mui/icons-material/PauseCircleOutline';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import MemoryOutlinedIcon from '@mui/icons-material/MemoryOutlined';
import MoreHorizIcon from '@mui/icons-material/MoreHoriz';
import TrackChangesOutlinedIcon from '@mui/icons-material/TrackChangesOutlined';
import { STATUS_VAR, type StatusName } from '../../theme/tokens';
import type { ModelAssignment, Ticket } from '../../types/prism';
import type { CardState, CardView } from './cardState';

const blip = keyframes`
  0%, 100% { opacity: .25; transform: scaleY(.5); }
  50% { opacity: 1; transform: scaleY(1); }
`;

/** Three bars that move while an agent works. Still when the person asks for less motion. */
export const ActivityMark: React.FC = () => (
  <Box
    component="span"
    aria-hidden
    data-testid="activity-mark"
    sx={{
      display: 'inline-flex',
      gap: '2px',
      alignItems: 'center',
      height: 14,
      '& i': {
        width: 3,
        height: 12,
        borderRadius: '2px',
        bgcolor: 'currentColor',
        animation: `${blip} 1s ease-in-out infinite`,
      },
      '& i:nth-of-type(2)': { animationDelay: '.15s' },
      '& i:nth-of-type(3)': { animationDelay: '.3s' },
      '@media (prefers-reduced-motion: reduce)': { '& i': { animation: 'none', opacity: 0.9, transform: 'none' } },
    }}
  >
    <i />
    <i />
    <i />
  </Box>
);

const TONE: Record<CardState, StatusName | null> = {
  idle: null,
  active: 'running',
  needs: 'needsYou',
  failed: 'error',
  usage: 'usage',
  paused: null,
  done: 'ok',
  replaced: null,
};

const ICON: Partial<Record<CardState, React.ElementType>> = {
  needs: PersonOutlineIcon,
  failed: ErrorOutlineIcon,
  usage: ScheduleOutlinedIcon,
  paused: PauseCircleOutlineIcon,
  done: CheckCircleOutlineIcon,
};

interface ChipProps {
  tone?: StatusName;
  title?: string;
  testId?: string;
  icon?: React.ReactNode;
  children: React.ReactNode;
}

const Chip: React.FC<ChipProps> = ({ tone, title, testId, icon, children }) => (
  <Box
    component="span"
    title={title}
    data-testid={testId}
    sx={(t: Theme) => ({
      display: 'inline-flex',
      alignItems: 'center',
      gap: '4px',
      height: 22,
      px: 1,
      borderRadius: `${t.prism.radius.pill}px`,
      fontSize: '12px',
      whiteSpace: 'nowrap',
      maxWidth: '100%',
      bgcolor: tone ? STATUS_VAR[tone].bg : t.prism.surface.sunken,
      border: `1px solid ${tone ? STATUS_VAR[tone].border : t.prism.border.hairline}`,
      color: tone ? STATUS_VAR[tone].fg : 'text.secondary',
      '& svg': { fontSize: 13 },
    })}
  >
    {icon}
    <span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{children}</span>
  </Box>
);

interface TicketCardProps {
  ticket: Ticket;
  view: CardView;
  selected: boolean;
  modelName: string;
  modelVia: string;
  milestoneVersion?: string;
  /** The scope chip: the scope's name, struck through while it is switched off. */
  scope?: { name: string; off: boolean } | null;
  /** Step ids of the workflow, in order, for the dots. */
  stepOrder: string[];
  /** The card's inline error (a refused request), if any. */
  error?: { text: string; onDismiss: () => void } | null;
  /** Shown under the card when an assign was only requested. */
  notice?: { text: string; error: boolean } | null;
  onSelect: () => void;
  onAnswer: () => void;
  onMenu: (anchor: HTMLElement | null, at?: { x: number; y: number }) => void;
}

/** Other names a step goes by in different workflows, so the dots still find it. */
const STEP_ALIAS: Record<string, string> = {
  make_it_green: 'implement',
  implementation: 'implement',
  qa: 'perform_qa',
  code_review: 'review',
};

function stepDots(order: string[], stepId: string | null): ('done' | 'current' | 'todo')[] | null {
  if (!stepId || order.length === 0) return null;
  let idx = order.indexOf(stepId);
  if (idx < 0 && STEP_ALIAS[stepId]) idx = order.indexOf(STEP_ALIAS[stepId]);
  if (idx < 0) return null;
  return order.map((_, i) => (i < idx ? 'done' : i === idx ? 'current' : 'todo'));
}

export const TicketCard: React.FC<TicketCardProps> = ({
  ticket,
  view,
  selected,
  modelName,
  modelVia,
  milestoneVersion,
  scope,
  stepOrder,
  error,
  notice,
  onSelect,
  onAnswer,
  onMenu,
}) => {
  const tone = TONE[view.state];
  const solid = tone ? STATUS_VAR[tone].solid : undefined;
  const Icon = ICON[view.state];
  const dots = view.state === 'active' ? stepDots(stepOrder, view.stepId) : null;
  const done = view.state === 'done';
  const label = `${ticket.id}, ${ticket.title}. ${view.spoken}`;

  return (
    <Box
      // A group, not a button: the card holds real buttons (the menu, the answer), and a control
      // must not nest another. Enter or Space on the focused card still opens its details.
      role="group"
      tabIndex={0}
      aria-label={label}
      aria-roledescription="ticket card"
      aria-current={selected ? 'true' : undefined}
      aria-keyshortcuts="Enter"
      data-testid={`kanban-card-${ticket.id}`}
      data-state={view.state}
      data-ticket={ticket.id}
      onClick={onSelect}
      onKeyDown={(e: React.KeyboardEvent) => {
        if (e.target !== e.currentTarget) return;
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          onSelect();
        } else if ((e.shiftKey && e.key === 'F10') || e.key === 'ContextMenu') {
          e.preventDefault();
          const menuButton = (e.currentTarget as HTMLElement).querySelector<HTMLElement>('[data-card-menu]');
          onMenu(menuButton);
        }
      }}
      onContextMenu={(e: React.MouseEvent) => {
        e.preventDefault();
        onMenu(null, { x: e.clientX + 2, y: e.clientY - 4 });
      }}
      sx={(t: Theme) => {
        const needsLook = view.state === 'needs' || view.state === 'failed';
        return {
          position: 'relative',
          width: '100%',
          minWidth: 0,
          boxSizing: 'border-box',
          py: done ? 1 : 1.5,
          pr: 1.5,
          pl: 1.5,
          borderRadius: `${t.prism.radius.card}px`,
          cursor: 'pointer',
          textAlign: 'left',
          color: 'text.primary',
          boxShadow: t.prism.elevation[1],
          border: `1px solid ${needsLook && tone ? STATUS_VAR[tone].border : t.prism.border.hairline}`,
          borderLeft: `3px solid ${solid ?? t.prism.border.strong}`,
          bgcolor:
            view.state === 'needs'
              ? `color-mix(in srgb, ${STATUS_VAR.needsYou.bg} 55%, ${t.prism.surface.raised})`
              : t.prism.surface.raised,
          ...(view.state === 'replaced' ? { borderStyle: 'dashed', borderLeftStyle: 'dashed' } : {}),
          outline: selected ? `2px solid ${t.prism.accent.fg}` : 'none',
          outlineOffset: 1,
          transition: `box-shadow ${t.prism.motion.fast}ms`,
          '&:hover': { boxShadow: t.prism.elevation[2] },
          '&:focus-visible': { outline: `2px solid ${t.prism.accent.fg}`, outlineOffset: 1 },
          '@media (prefers-reduced-motion: reduce)': { transition: 'none' },
        };
      }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, pr: 3.5 }}>
        <Typography
          component="span"
          sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px', color: 'text.secondary' })}
        >
          {ticket.id}
        </Typography>
        {milestoneVersion && (
          <Typography component="span" sx={{ fontSize: '12px', color: 'text.secondary' }}>
            {milestoneVersion}
          </Typography>
        )}
      </Box>
      {scope && (
        <Box sx={{ mt: 0.5 }}>
          <Chip testId={`card-scope-${ticket.id}`} title={scope.off ? `${scope.name} is switched off` : scope.name} icon={<TrackChangesOutlinedIcon />}>
            <span style={scope.off ? { textDecoration: 'line-through' } : undefined}>{scope.name}</span>
          </Chip>
        </Box>
      )}

      <Box
        component="button"
        type="button"
        data-card-menu
        data-testid={`kanban-card-menu-${ticket.id}`}
        aria-label={`Actions for ${ticket.id}`}
        aria-haspopup="menu"
        onClick={(e: React.MouseEvent<HTMLElement>) => {
          e.stopPropagation();
          onMenu(e.currentTarget);
        }}
        onKeyDown={(e: React.KeyboardEvent) => e.stopPropagation()}
        sx={(t: Theme) => ({
          position: 'absolute',
          top: 6,
          right: 4,
          width: 24,
          height: 24,
          p: 0,
          border: 0,
          bgcolor: 'transparent',
          borderRadius: `${t.prism.radius.control}px`,
          display: 'grid',
          placeItems: 'center',
          color: 'text.secondary',
          cursor: 'pointer',
          '&:hover': { bgcolor: t.prism.action.hover },
          '&:focus-visible': { outline: `2px solid ${t.prism.accent.fg}` },
        })}
      >
        <MoreHorizIcon sx={{ fontSize: 18 }} />
      </Box>

      <Typography
        sx={{
          fontSize: '13px',
          fontWeight: done ? 500 : 600,
          lineHeight: 1.35,
          pr: 3,
          display: '-webkit-box',
          WebkitLineClamp: 3,
          WebkitBoxOrient: 'vertical',
          overflow: 'hidden',
          overflowWrap: 'anywhere',
        }}
      >
        {ticket.title}
      </Typography>

      {view.line && (
        <Box
          data-testid={`card-step-${ticket.id}`}
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 1,
            mt: done ? 0.5 : 1,
            fontSize: done ? '12px' : '13px',
            fontWeight: done ? 500 : 600,
            color: tone ? STATUS_VAR[tone].fg : 'text.secondary',
            minWidth: 0,
          }}
        >
          {view.state === 'active' ? (
            <ActivityMark />
          ) : (
            Icon && <Icon sx={{ fontSize: 16, flex: 'none' }} aria-hidden />
          )}
          <span style={{ minWidth: 0, overflowWrap: 'anywhere' }}>{view.line}</span>
        </Box>
      )}

      {dots && (
        <Box aria-hidden data-testid={`card-dots-${ticket.id}`} sx={{ display: 'flex', gap: '3px', mt: 1 }}>
          {dots.map((d, i) => (
            <Box
              key={i}
              data-dot={d}
              sx={(t: Theme) => ({
                flex: 1,
                height: 3,
                borderRadius: '2px',
                bgcolor:
                  d === 'done'
                    ? STATUS_VAR.ok.solid
                    : d === 'current'
                      ? STATUS_VAR.running.solid
                      : t.prism.border.hairline,
              })}
            />
          ))}
        </Box>
      )}

      {!done && (
        <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.75, alignItems: 'center', mt: 1 }}>
          <ModelChip ticket={ticket} name={modelName} via={modelVia} />
          {view.elapsed && (
            <Chip testId={`card-elapsed-${ticket.id}`} title="Time in this step" icon={<ScheduleOutlinedIcon />}>
              {view.elapsed}
            </Chip>
          )}
          {view.idleChip && (
            <Chip
              tone={view.idleChip.tone === 'ok' ? 'ok' : 'waiting'}
              testId={view.idleChip.kind === 'scope' ? `card-scope-wait-${ticket.id}` : `card-idle-${ticket.id}`}
            >
              {view.idleChip.text}
            </Chip>
          )}
          {view.usageChip && (
            <span data-testid={`kanban-usage-wait-${ticket.id}`} style={{ display: 'inline-flex' }}>
              <Chip tone="usage" icon={<ScheduleOutlinedIcon />}>
                {view.usageChip}
              </Chip>
            </span>
          )}
          {view.answerable && (
            <Box
              component="button"
              type="button"
              data-testid={`card-answer-${ticket.id}`}
              onClick={(e: React.MouseEvent) => {
                e.stopPropagation();
                onAnswer();
              }}
              onKeyDown={(e: React.KeyboardEvent) => e.stopPropagation()}
              sx={(t: Theme) => ({
                display: 'inline-flex',
                alignItems: 'center',
                height: 22,
                px: 1.25,
                fontSize: '12px',
                fontWeight: 600,
                cursor: 'pointer',
                borderRadius: `${t.prism.radius.pill}px`,
                bgcolor: view.state === 'failed' ? STATUS_VAR.error.bg : STATUS_VAR.needsYou.bg,
                border: `1px solid ${view.state === 'failed' ? STATUS_VAR.error.border : STATUS_VAR.needsYou.border}`,
                color: view.state === 'failed' ? STATUS_VAR.error.fg : STATUS_VAR.needsYou.fg,
                '&:focus-visible': { outline: `2px solid ${t.prism.accent.fg}` },
              })}
            >
              Answer
            </Box>
          )}
        </Box>
      )}

      {notice && notice.text && (
        <Typography
          data-testid={`kanban-assign-notice-${ticket.id}`}
          sx={{ mt: 1, fontSize: '12px', color: notice.error ? STATUS_VAR.error.fg : STATUS_VAR.ok.fg }}
        >
          {notice.text}
        </Typography>
      )}
      {error && (
        <Box
          role="alert"
          data-testid={`kanban-card-error-${ticket.id}`}
          sx={{
            mt: 1,
            p: 1,
            fontSize: '12px',
            borderRadius: '4px',
            color: STATUS_VAR.error.fg,
            bgcolor: STATUS_VAR.error.bg,
            border: `1px solid ${STATUS_VAR.error.border}`,
          }}
        >
          {error.text}{' '}
          <Box
            component="button"
            type="button"
            data-testid={`kanban-card-error-dismiss-${ticket.id}`}
            onClick={(e: React.MouseEvent) => {
              e.stopPropagation();
              error.onDismiss();
            }}
            onKeyDown={(e: React.KeyboardEvent) => e.stopPropagation()}
            sx={{
              border: 'none',
              bgcolor: 'transparent',
              color: 'inherit',
              textDecoration: 'underline',
              cursor: 'pointer',
              fontSize: '12px',
              p: 0,
            }}
          >
            Dismiss
          </Box>
        </Box>
      )}
    </Box>
  );
};

const ModelChip: React.FC<{ ticket: Ticket; name: string; via: string }> = ({ ticket, name, via }) => {
  const a: ModelAssignment = ticket.model_assignment;
  return (
    <Tooltip
      arrow
      placement="top"
      title={
        <Box sx={{ maxWidth: 260 }}>
          <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>{via}</Typography>
          <Typography sx={{ fontSize: '12px', mb: 0.5 }}>
            {a.user_override ? 'Chosen by you' : 'Chosen by PRISM'}
          </Typography>
          <Typography component="div" sx={{ fontSize: '12px' }}>
            <MarkdownView source={a.rationale} variant="inline" />
          </Typography>
          <Typography sx={{ fontSize: '12px', opacity: 0.8, mt: 0.5 }}>
            Context: {a.context_tokens.toLocaleString()} tokens
          </Typography>
        </Box>
      }
    >
      <Box
        component="span"
        tabIndex={-1}
        data-testid={`model-badge-${ticket.id}`}
        data-model={a.model}
        sx={(t: Theme) => ({
          display: 'inline-flex',
          alignItems: 'center',
          gap: '4px',
          height: 22,
          px: 1,
          borderRadius: `${t.prism.radius.pill}px`,
          fontSize: '12px',
          color: 'text.secondary',
          bgcolor: t.prism.surface.sunken,
          border: `1px solid ${t.prism.border.hairline}`,
          whiteSpace: 'nowrap',
          '& svg': { fontSize: 13 },
        })}
      >
        <MemoryOutlinedIcon aria-hidden />
        {name}
        {a.user_override && <span title="Chosen by you">*</span>}
      </Box>
    </Tooltip>
  );
};
