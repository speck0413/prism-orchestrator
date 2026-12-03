// One new ticket in the review: its id, title, what "done" means, what it builds on (chips that open
// the finished ticket) and which model builds it.
import React from 'react';
import { Box, Chip, Typography } from '@mui/material';
import CheckIcon from '@mui/icons-material/Check';
import type { Ticket } from '../../types/prism';
import { modelDisplayName } from '../../utils/words';
import { useModelCatalog } from '../models/useModelCatalog';

interface NewTicketRowProps {
  ticket: Ticket;
  /** The project's tickets before the new work, by id. */
  existing: Map<string, Ticket>;
  /** The version of the milestone a finished ticket belongs to, by milestone id. */
  versionOf: (milestoneId: string | null) => string | null;
  newIds: Set<string>;
  waitsFor: string[];
  onOpenTicket: (el: HTMLElement, ticket: Ticket) => void;
}

export const NewTicketRow: React.FC<NewTicketRowProps> = ({ ticket, existing, versionOf, newIds, waitsFor, onOpenTicket }) => {
  const { entries } = useModelCatalog();
  const builtOn = ticket.depends_on.filter((d) => existing.has(d));
  const after = ticket.depends_on.filter((d) => newIds.has(d));
  const doneWhen = ticket.acceptance_criteria?.filter((c) => c.trim()) ?? [];
  return (
    <Box
      data-testid={`add-ticket-${ticket.id}`}
      sx={{ display: 'flex', gap: 1.5, py: 1.25, borderTop: 1, borderColor: 'divider', alignItems: 'flex-start' }}
    >
      <Typography sx={{ fontFamily: 'monospace', fontSize: '13px', fontWeight: 700, flex: 'none', pt: '2px' }}>{ticket.id}</Typography>
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>{ticket.title}</Typography>
        {doneWhen.length > 0 && (
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }} data-testid={`add-done-when-${ticket.id}`}>
            Done when: {doneWhen.join('; ')}
          </Typography>
        )}
        {(builtOn.length > 0 || after.length > 0) && (
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.75, flexWrap: 'wrap', mt: 0.5 }}>
            {builtOn.length > 0 && <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>Builds on</Typography>}
            {builtOn.map((id) => {
              const t = existing.get(id) as Ticket;
              const done = t.status === 'verified';
              const version = versionOf(t.milestone_id);
              const words = `${t.id} ${t.title} · ${done ? 'done' : 'not done yet'}${version ? `, part of ${version}` : ''}`;
              return (
                <Chip
                  key={id}
                  size="small"
                  clickable
                  color={done ? 'success' : 'default'}
                  variant="outlined"
                  icon={done ? <CheckIcon /> : undefined}
                  label={id}
                  title={words}
                  aria-label={words}
                  data-testid={`add-builds-on-${id}`}
                  data-ticket-status={t.status}
                  onClick={(e) => onOpenTicket(e.currentTarget, t)}
                />
              );
            })}
            {after.length > 0 && (
              <Typography sx={{ fontSize: '12px', color: 'text.secondary' }} data-testid={`add-after-${ticket.id}`}>
                After {after.join(', ')}
              </Typography>
            )}
          </Box>
        )}
        {waitsFor.map((w) => (
          <Typography key={w} sx={{ fontSize: '12px', color: 'text.secondary', mt: 0.5 }} data-testid={`add-waits-${ticket.id}-${w}`}>
            {w} now waits for this.
          </Typography>
        ))}
      </Box>
      <Chip size="small" variant="outlined" label={modelDisplayName(ticket.model_assignment.model, entries)} sx={{ flex: 'none' }} />
    </Box>
  );
};
