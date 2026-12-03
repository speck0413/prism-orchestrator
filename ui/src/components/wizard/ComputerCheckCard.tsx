// "This computer is ready": the one collapsed card under the start choices. It opens by itself when
// something the wizard needs is missing, with the problem first, and Continue stays off until it is
// fixed and checked again. Nothing here calls a model.
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Accordion, AccordionDetails, AccordionSummary, Box, Typography } from '@mui/material';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import RemoveCircleOutlineIcon from '@mui/icons-material/RemoveCircleOutline';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import { BusyButton } from '../BusyButton';
import { checkComputer } from '../../api/prismClient';
import { STATUS_VAR } from '../../theme/tokens';
import type { FacetTokens } from '../../theme/facetTheme';
import type { ComputerCheck } from '../../types/prism';
import { toolVersionWords } from '../../utils/words';

export interface ComputerStatus {
  /** A look at the computer is under way. */
  checking: boolean;
  /** Something the wizard needs is missing (Continue stays off). */
  blocked: boolean;
}

interface Row {
  id: string;
  title: string;
  detail: string;
  tone: 'ok' | 'bad' | 'info';
  required: boolean;
}

/** The rows of the card, the failing ones first. */
export function computerRows(check: ComputerCheck): Row[] {
  const c = check.claude;
  const rows: Row[] = [];
  if (!c.found) {
    rows.push({
      id: 'claude-installed',
      title: 'Claude Code was not found',
      detail:
        'Install Claude Code (see docs.claude.com/en/docs/claude-code), or say where it is in Settings › AI tools, then press Check again.',
      tone: 'bad',
      required: true,
    });
  } else {
    const version = toolVersionWords(c.version, { name: 'claude', display_name: 'Claude Code' });
    rows.push({
      id: 'claude-installed',
      title: 'Claude Code is installed',
      detail: [version && `Version ${version}`, c.path && `found at ${c.path}`].filter(Boolean).join(', ') || 'Found on this computer.',
      tone: 'ok',
      required: true,
    });
    if (c.signed_in === false) {
      rows.push({
        id: 'claude-signed-in',
        title: 'Claude Code is not signed in',
        detail: 'Run claude in a terminal and sign in when it asks, then press Check again.',
        tone: 'bad',
        required: true,
      });
    } else if (c.signed_in === true) {
      rows.push({
        id: 'claude-signed-in',
        title: 'Claude Code is signed in',
        detail: 'Read from its own sign-in status. No question was sent to a model.',
        tone: 'ok',
        required: true,
      });
    } else {
      rows.push({
        id: 'claude-signed-in',
        title: 'Sign-in not checked',
        detail: 'This version of Claude Code cannot say whether it is signed in without sending a question, so PRISM does not ask. You will be told if it needs signing in.',
        tone: 'info',
        required: false,
      });
    }
  }
  rows.push(
    check.git.found
      ? {
          id: 'git',
          title: 'Git is installed',
          detail: `${check.git.version ? `Version ${check.git.version}. ` : ''}PRISM uses it to keep every change safe.`,
          tone: 'ok',
          required: true,
        }
      : {
          id: 'git',
          title: 'Git was not found',
          detail: 'PRISM keeps every change in Git. Install it from git-scm.com, then press Check again.',
          tone: 'bad',
          required: true,
        },
  );
  rows.push(
    check.gh.found
      ? {
          id: 'gh',
          title: 'GitHub CLI (optional)',
          detail: `${check.gh.version ? `Version ${check.gh.version}, ` : ''}${check.gh.signed_in ? 'signed in' : 'not signed in'}. Only used to list your repositories.`,
          tone: 'ok',
          required: false,
        }
      : {
          id: 'gh',
          title: 'GitHub CLI (optional)',
          detail: 'Not found. Only needed to pick from your repositories; a pasted link works without it.',
          tone: 'info',
          required: false,
        },
  );
  const found = check.others.filter((t) => t.found);
  rows.push({
    id: 'others',
    title: 'Other AI coding tools',
    detail: found.length
      ? found.map((t) => `${t.display_name}${t.version ? ` ${toolVersionWords(t.version, t)}` : ''}`).join(', ')
      : 'None found. That is fine: Claude Code is all you need.',
    tone: found.length ? 'ok' : 'info',
    required: false,
  });
  return [...rows.filter((r) => r.tone === 'bad'), ...rows.filter((r) => r.tone !== 'bad')];
}

function summaryText(check: ComputerCheck, rows: Row[]): string {
  const bad = rows.filter((r) => r.tone === 'bad');
  if (bad.length) return `This computer needs a fix: ${bad.map((r) => r.title.toLowerCase()).join(', ')}`;
  const c = check.claude;
  const version = toolVersionWords(c.version, { name: 'claude', display_name: 'Claude Code' });
  const claude = `Claude Code${version ? ` ${version}` : ''} is ${c.signed_in === true ? 'signed in' : 'installed'}`;
  return `This computer is ready: ${claude}, Git${check.git.version ? ` ${check.git.version}` : ''} is installed`;
}

interface Props {
  tokens: FacetTokens;
  workspaceRoot?: string;
  onStatus: (status: ComputerStatus) => void;
}

export const ComputerCheckCard: React.FC<Props> = ({ tokens, workspaceRoot, onStatus }) => {
  const [check, setCheck] = useState<ComputerCheck | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [checking, setChecking] = useState(true);
  const [open, setOpen] = useState(false);
  const alive = useRef(true);
  const status = useRef(onStatus);
  status.current = onStatus;

  const run = useCallback(
    async (fresh: boolean) => {
      setChecking(true);
      status.current({ checking: true, blocked: true });
      try {
        const next = await checkComputer(fresh, workspaceRoot);
        if (!alive.current) return;
        setCheck(next);
        setFailed(null);
        const blocked = computerRows(next).some((r) => r.tone === 'bad' && r.required);
        setOpen(blocked);
        status.current({ checking: false, blocked });
      } catch (err) {
        if (!alive.current) return;
        // A check that cannot run never blocks the wizard.
        setFailed(err instanceof Error ? err.message : String(err));
        status.current({ checking: false, blocked: false });
      } finally {
        if (alive.current) setChecking(false);
      }
    },
    [workspaceRoot],
  );

  useEffect(() => {
    alive.current = true;
    void run(false);
    return () => {
      alive.current = false;
    };
  }, [run]);

  const rows = check ? computerRows(check) : [];
  const problem = rows.some((r) => r.tone === 'bad');
  const summary = checking && !check ? 'Checking this computer…' : failed ? 'This computer could not be checked' : check ? summaryText(check, rows) : '';
  const icon = problem || failed ? <ErrorOutlineIcon sx={{ color: STATUS_VAR.error.fg }} /> : <CheckCircleOutlineIcon sx={{ color: checking && !check ? tokens.textMuted : STATUS_VAR.ok.fg }} />;

  return (
    <Accordion
      disableGutters
      square
      elevation={0}
      expanded={open || problem}
      onChange={(_e, next) => !problem && setOpen(next)}
      data-testid="wizard-computer-check"
      data-state={checking && !check ? 'checking' : problem ? 'problem' : 'ready'}
      sx={{ border: `1px solid ${tokens.border}`, borderRadius: 1, bgcolor: tokens.panelBg, '&:before': { display: 'none' } }}
    >
      <AccordionSummary expandIcon={problem ? null : <ExpandMoreIcon />} data-testid="wizard-computer-summary" sx={{ px: 2, minHeight: 48 }}>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          {icon}
          <Typography sx={{ fontSize: '14px' }} data-testid="wizard-computer-summary-text">
            {summary}
          </Typography>
        </Box>
      </AccordionSummary>
      <AccordionDetails sx={{ px: 2, pt: 0, pb: 2, display: 'flex', flexDirection: 'column', gap: 1.5 }}>
        {failed && (
          <Typography sx={{ fontSize: '12px', color: tokens.textMuted }} data-testid="wizard-computer-error">
            {failed}
          </Typography>
        )}
        {rows.map((r) => (
          <Box
            key={r.id}
            data-testid={`wizard-check-${r.id}`}
            data-tone={r.tone}
            sx={{ display: 'flex', gap: 1.5, alignItems: 'flex-start' }}
          >
            {r.tone === 'ok' ? (
              <CheckCircleOutlineIcon fontSize="small" sx={{ color: STATUS_VAR.ok.fg, mt: '1px' }} />
            ) : r.tone === 'bad' ? (
              <ErrorOutlineIcon fontSize="small" sx={{ color: STATUS_VAR.error.fg, mt: '1px' }} />
            ) : (
              <RemoveCircleOutlineIcon fontSize="small" sx={{ color: tokens.textMuted, mt: '1px' }} />
            )}
            <Box>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>{r.title}</Typography>
              <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>{r.detail}</Typography>
            </Box>
          </Box>
        ))}
        <Box>
          <BusyButton
            size="small"
            variant="outlined"
            data-testid="wizard-check-again"
            busy={checking}
            busyLabel="Checking…"
            onClick={() => void run(true)}
          >
            Check again
          </BusyButton>
        </Box>
      </AccordionDetails>
    </Accordion>
  );
};
