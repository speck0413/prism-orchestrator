// The Specification view (design spec H1 row 1, batch M7): the project's real specification file in the document
// editor, with the plan rail beside it. When the file is missing it offers to write a starter from the plan.
import React from 'react';
import { Box, Button, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import DescriptionOutlinedIcon from '@mui/icons-material/DescriptionOutlined';
import type { TicketDag } from '../types/prism';
import { SpecRail } from './SpecRail';

/** The first text of a specification written from the plan: the name, the milestones and one section per slice. */
export function starterSpec(dag: TicketDag): string {
  const lines: string[] = [`# ${dag.project_name}`, '', '## Overview', '', `Project ID: ${dag.project_id}`, ''];
  lines.push(`Layers: ${dag.architectural_layers.join(' → ')}`, '');
  if (dag.milestones.length > 0) {
    lines.push('## Release milestones', '');
    for (const m of dag.milestones) lines.push(`- ${m.version} — ${m.label} (slices: ${m.required_tickets.join(', ')})`);
    lines.push('');
  }
  if (dag.tickets.length > 0) {
    lines.push('## Slices', '');
    for (const t of dag.tickets) lines.push(`### ${t.id}: ${t.title}`, '', t.description.trim(), '');
  }
  return lines.join('\n');
}

interface SpecificationViewProps {
  active: boolean;
  specPath: string;
  dag: TicketDag;
  selectedTicketId: string | null;
  onSelectTicket: (ticketId: string) => void;
  /** The specification file does not exist. */
  missing: boolean;
  /** The file has not been read yet. */
  loading: boolean;
  creating: boolean;
  onCreate: () => void;
  /** A build is running: agents read the file at the start of every step. */
  running: boolean;
  /** The editor (null until the file has been read). */
  children: React.ReactNode;
}

export const SpecificationView: React.FC<SpecificationViewProps> = ({
  active,
  specPath,
  dag,
  selectedTicketId,
  onSelectTicket,
  missing,
  loading,
  creating,
  onCreate,
  running,
  children,
}) => (
  <Box
    data-testid="view-prd"
    sx={{ display: active ? 'flex' : 'none', flex: 1, minHeight: 0, flexDirection: 'column' }}
  >
    {running && (
      <Typography
        data-testid="spec-running-hint"
        role="note"
        sx={(t: Theme) => ({
          flex: 'none',
          px: 4,
          py: 1,
          fontSize: '12px',
          color: t.prism.status.running.fg,
          backgroundColor: t.prism.status.running.bg,
          borderBottom: `1px solid ${t.prism.status.running.border}`,
        })}
      >
        Agents pick up a change at the start of their next step
      </Typography>
    )}
    <Box sx={{ display: 'flex', flex: 1, minHeight: 0 }}>
      <Box sx={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column' }}>
        {missing ? (
          <Box
            data-testid="spec-missing"
            sx={{ m: 'auto', maxWidth: 420, textAlign: 'center', display: 'grid', gap: 3, justifyItems: 'center', p: 6 }}
          >
            <DescriptionOutlinedIcon sx={{ fontSize: 40, color: 'text.secondary' }} />
            <Typography sx={{ fontSize: '16px', fontWeight: 600 }}>This project has no specification file yet</Typography>
            <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>
              It would be <code>{specPath}</code>. PRISM can write a first version from the plan, which you can then edit.
            </Typography>
            <Button data-testid="spec-create" variant="contained" disabled={creating} onClick={onCreate}>
              Create the specification
            </Button>
          </Box>
        ) : loading ? (
          <Typography data-testid="spec-loading" sx={{ m: 'auto', fontSize: '13px', color: 'text.secondary' }}>
            Opening {specPath}…
          </Typography>
        ) : (
          children
        )}
      </Box>
      <SpecRail specPath={specPath} dag={dag} selectedTicketId={selectedTicketId} onSelectTicket={onSelectTicket} />
    </Box>
  </Box>
);
