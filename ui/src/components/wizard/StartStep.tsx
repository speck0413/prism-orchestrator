// Step 1: how to start. Three cards (one radio group; the arrow keys move the choice, Enter
// continues) and, under them, the collapsed "This computer is ready" card.
import React, { useRef } from 'react';
import { Box, Typography } from '@mui/material';
import AddCircleOutlineIcon from '@mui/icons-material/AddCircleOutline';
import FolderOpenOutlinedIcon from '@mui/icons-material/FolderOpenOutlined';
import CloudDownloadOutlinedIcon from '@mui/icons-material/CloudDownloadOutlined';
import type { FacetTokens } from '../../theme/facetTheme';
import { ComputerCheckCard, type ComputerStatus } from './ComputerCheckCard';
import type { WizardSource } from './wizardModel';

const CARDS: { id: WizardSource; title: string; hint: string; icon: React.ReactNode }[] = [
  {
    id: 'new',
    title: 'Start something new',
    hint: 'Describe an idea. PRISM plans it and builds it in a new folder.',
    icon: <AddCircleOutlineIcon />,
  },
  {
    id: 'import',
    title: 'Bring in a folder on this computer',
    hint: 'You already have code. PRISM reads it, then plans what you ask for next.',
    icon: <FolderOpenOutlinedIcon />,
  },
  {
    id: 'github',
    title: 'Start from a GitHub repository',
    hint: 'Paste a link or pick one of yours. PRISM copies it to this computer, then carries on from there.',
    icon: <CloudDownloadOutlinedIcon />,
  },
];

interface Props {
  tokens: FacetTokens;
  source: WizardSource;
  onChoose: (source: WizardSource) => void;
  onContinue: () => void;
  workspaceRoot?: string;
  onComputerStatus: (status: ComputerStatus) => void;
}

export const StartStep: React.FC<Props> = ({ tokens, source, onChoose, onContinue, workspaceRoot, onComputerStatus }) => {
  const refs = useRef<Record<string, HTMLElement | null>>({});
  const move = (delta: number) => {
    const at = CARDS.findIndex((c) => c.id === source);
    const next = CARDS[(at + delta + CARDS.length) % CARDS.length];
    onChoose(next.id);
    refs.current[next.id]?.focus();
  };
  return (
    <Box data-testid="wizard-step-start" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <Box>
        <Typography component="h3" sx={{ fontSize: '16px', fontWeight: 600 }}>
          How do you want to start?
        </Typography>
        <Typography sx={{ fontSize: '14px', color: tokens.textMuted }}>
          All three end the same way: a plan you review, then PRISM builds it.
        </Typography>
      </Box>
      <Box
        role="radiogroup"
        aria-label="How do you want to start?"
        data-testid="wizard-start-cards"
        sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: 'repeat(3, 1fr)' }, gap: 1.5 }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
            e.preventDefault();
            move(1);
          } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
            e.preventDefault();
            move(-1);
          } else if (e.key === 'Enter') {
            e.preventDefault();
            onContinue();
          }
        }}
      >
        {CARDS.map((card) => {
          const selected = card.id === source;
          return (
            <Box
              key={card.id}
              ref={(el: HTMLElement | null) => {
                refs.current[card.id] = el;
              }}
              role="radio"
              aria-checked={selected}
              tabIndex={selected ? 0 : -1}
              data-testid={`wizard-start-${card.id}`}
              onClick={() => onChoose(card.id)}
              sx={{
                p: 2,
                cursor: 'pointer',
                display: 'flex',
                flexDirection: 'column',
                gap: 0.75,
                border: `${selected ? 2 : 1}px solid ${selected ? tokens.accent : tokens.border}`,
                m: selected ? 0 : '1px',
                bgcolor: selected ? tokens.selectionBg : 'transparent',
                borderRadius: 1,
                '&:hover': { bgcolor: tokens.hoverBg },
                '&:focus-visible': { outline: `2px solid ${tokens.focusRing}`, outlineOffset: 2 },
              }}
            >
              <Box sx={{ color: selected ? tokens.focusRing : tokens.textMuted, display: 'flex' }}>{card.icon}</Box>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>{card.title}</Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>{card.hint}</Typography>
            </Box>
          );
        })}
      </Box>
      <ComputerCheckCard tokens={tokens} workspaceRoot={workspaceRoot} onStatus={onComputerStatus} />
    </Box>
  );
};
