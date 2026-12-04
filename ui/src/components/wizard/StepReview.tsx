// The new-project wizard's Review step: what was planned, in the order a person decides on it.
import React from 'react';
import {
  Box,
  Button,
  Collapse,
  FormControlLabel,
  Radio,
  RadioGroup,
  TextField,
  Typography,
} from '@mui/material';
import AutoAwesomeOutlinedIcon from '@mui/icons-material/AutoAwesomeOutlined';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import WarningAmberOutlinedIcon from '@mui/icons-material/WarningAmberOutlined';
import { STATUS_VAR } from '../../theme/tokens';
import { MarkdownView } from '../../markdown/MarkdownView';
import type { PermissionPreview, PrerequisiteStatus, GeneratedProjectPlan, Ticket } from '../../types/prism';
import { capText, costText, harnessLabel, planNumbers, type CapChoice } from './planModel';

interface StepReviewProps {
  plan: GeneratedProjectPlan;
  projectName: string;
  importMode: boolean;
  harness: string;
  planningModel: string;
  executionModel: string;
  permissionPreview: PermissionPreview | null;
  capChoice: CapChoice;
  capAmount: string;
  capInvalid: boolean;
  onCap: (choice: CapChoice, amount: string) => void;
  prerequisites: PrerequisiteStatus[] | null;
  /** Count of suggestions in "Tighten the plan"; 0 hides the section. */
  suggestions: number;
  tightenOpen: boolean;
  /** The answers were added to the plan. */
  tightenDone: boolean;
  onTightenToggle: () => void;
  tighten: React.ReactNode;
  /** The change-the-technology link and its box. */
  stack: React.ReactNode;
  /** Gate commands of an imported project (editable). */
  gates?: React.ReactNode;
  createError: string | null;
  applyNote: string | null;
}

const Heading: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <Typography component="h4" sx={{ fontSize: '13px', fontWeight: 600, m: 0 }}>
    {children}
  </Typography>
);

const card = { border: 1, borderColor: 'divider', borderRadius: 1, p: 2 } as const;

export const StepReview: React.FC<StepReviewProps> = (p) => {
  const { plan } = p;
  const numbers = planNumbers(plan);
  const dag = plan.dag;
  const warnings = plan.warnings ?? [];
  const [openMilestones, setOpenMilestones] = React.useState<Record<string, boolean>>({});
  const [openTickets, setOpenTickets] = React.useState<Record<string, boolean>>({});
  const firstMilestone = dag.milestones[0]?.id;
  const isOpen = (id: string) => openMilestones[id] ?? id === firstMilestone;
  const missing = (p.prerequisites ?? []).filter((x) => !x.present);
  const budget = plan.budget ?? null;

  const ticketRow = (t: Ticket) => {
    const open = openTickets[t.id] ?? false;
    const criteria = t.acceptance_criteria ?? [];
    const paths = t.owned_paths ?? [];
    return (
      <Box key={t.id} data-testid={`wizard-slice-row-${t.id}`} sx={{ px: 1.5, py: 0.75, border: 1, borderColor: 'divider', borderRadius: 1 }}>
        <Box
          component="button"
          type="button"
          data-testid={`wizard-slice-toggle-${t.id}`}
          aria-expanded={open}
          onClick={() => setOpenTickets((prev) => ({ ...prev, [t.id]: !open }))}
          sx={{ width: '100%', display: 'flex', alignItems: 'center', gap: 1, border: 'none', bgcolor: 'transparent', color: 'inherit', cursor: 'pointer', textAlign: 'left', fontSize: '13px', fontFamily: 'inherit', p: 0 }}
        >
          <ExpandMoreIcon sx={{ fontSize: 18, transform: open ? 'none' : 'rotate(-90deg)' }} />
          <strong>{t.id}</strong>
          <span style={{ flex: 1 }}>{t.title}</span>
          <Typography component="span" sx={{ color: 'text.secondary', flexShrink: 0, fontSize: '12px' }}>
            {criteria.length} {criteria.length === 1 ? 'check' : 'checks'}
            {t.depends_on.length > 0 ? ` · after ${t.depends_on.join(', ')}` : ''}
          </Typography>
        </Box>
        {open && (
          <Box data-testid={`wizard-slice-criteria-${t.id}`} sx={{ mt: 0.75, pl: 3.5, fontSize: '13px' }}>
            <Box sx={{ fontSize: '13px', color: 'text.secondary' }}>
              <MarkdownView source={t.description} variant="message" compact testId={`wizard-slice-description-${t.id}`} />
            </Box>
            <Typography sx={{ fontSize: '13px', fontWeight: 600, mt: 0.5 }}>Done when</Typography>
            {criteria.length === 0 ? (
              <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>No checks listed.</Typography>
            ) : (
              <Box component="ol" sx={{ m: 0, pl: 2.5 }}>
                {criteria.map((criterion, idx) => (
                  <li key={idx}>
                    <MarkdownView source={criterion} variant="inline" />
                  </li>
                ))}
              </Box>
            )}
            {paths.length > 0 && (
              <Typography sx={{ fontSize: '12px', color: 'text.secondary', mt: 0.5 }}>Files: {paths.join(', ')}</Typography>
            )}
            <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
              Built by {t.model_assignment.model} · touches {t.layers_impacted.join(', ')}
            </Typography>
          </Box>
        )}
      </Box>
    );
  };

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 2.5 }}>
      <Box
        data-testid="wizard-plan-stats"
        sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: 2, p: 1.5, border: 1, borderColor: 'divider', borderRadius: 1 }}
      >
        <Box>
          <Typography data-testid="wizard-stat-tickets" sx={{ fontSize: '20px', fontWeight: 700 }}>
            {numbers.tickets}
          </Typography>
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{numbers.tickets === 1 ? 'ticket' : 'tickets'}</Typography>
        </Box>
        <Box>
          <Typography data-testid="wizard-stat-milestones" sx={{ fontSize: '20px', fontWeight: 700 }}>
            {numbers.milestones}
          </Typography>
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{numbers.milestones === 1 ? 'milestone' : 'milestones'}</Typography>
        </Box>
        {numbers.cost && (
          <Box>
            <Typography data-testid="wizard-stat-cost" sx={{ fontSize: '20px', fontWeight: 700 }}>
              {costText(numbers.cost)}
            </Typography>
            <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>estimated cost</Typography>
          </Box>
        )}
      </Box>

      <Box data-testid="wizard-ai-summary" sx={{ ...card, display: 'flex', flexDirection: 'column', gap: 0.5 }}>
        <Typography sx={{ fontSize: '14px' }}>
          <strong>{dag.project_name}</strong> will be built with <strong>{harnessLabel(p.harness)}</strong>
          {plan.stack ? <> using {plan.stack}{p.importMode ? ' (existing)' : ''}</> : null}.
        </Typography>
        <Typography data-testid="wizard-model-summary" sx={{ fontSize: '13px', color: 'text.secondary' }}>
          Planned and reviewed by <strong>{p.planningModel}</strong> · Built by <strong>{p.executionModel}</strong>
        </Typography>
        {p.permissionPreview && (
          <Typography data-testid="wizard-agents-may-run" sx={{ fontSize: '13px', color: 'text.secondary' }}>
            {p.permissionPreview.mode === 'allow_everything'
              ? 'Agents may run: any command (change in Settings)'
              : `Agents may run: ${p.permissionPreview.project_commands} project commands (change in Settings)`}
          </Typography>
        )}
        {p.stack}
      </Box>

      {p.gates}

      {warnings.length > 0 && (
        <Box
          data-testid="wizard-plan-warnings"
          sx={{ display: 'flex', gap: 1.5, p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.needsYou.border, bgcolor: STATUS_VAR.needsYou.bg }}
        >
          <WarningAmberOutlinedIcon sx={{ color: STATUS_VAR.needsYou.fg }} />
          <Box sx={{ minWidth: 0 }}>
            <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
              The planner could not fix {warnings.length} {warnings.length === 1 ? 'thing' : 'things'} by itself
            </Typography>
            <Typography sx={{ fontSize: '13px' }}>You can still create the project, or go back and plan it again.</Typography>
            <Box component="ul" sx={{ m: 0, mt: 0.5, pl: 2.5, maxHeight: 120, overflowY: 'auto' }}>
              {warnings.map((warning, idx) => (
                <li key={idx} data-testid={`wizard-plan-warning-${idx}`}>
                  <strong>{warning.subject}</strong>: <MarkdownView source={warning.message} variant="inline" />
                </li>
              ))}
            </Box>
          </Box>
        </Box>
      )}

      <Box data-testid="wizard-slice-list" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
        <Heading>
          What will be built ({numbers.tickets} {numbers.tickets === 1 ? 'ticket' : 'tickets'})
        </Heading>
        {dag.milestones.map((milestone) => {
          const tickets = dag.tickets.filter((t) => t.milestone_id === milestone.id);
          const open = isOpen(milestone.id);
          return (
            <Box key={milestone.id} sx={{ ...card, py: 1, display: 'flex', flexDirection: 'column', gap: 0.75 }}>
              <Box
                component="button"
                type="button"
                data-testid={`wizard-milestone-${milestone.id}`}
                aria-expanded={open}
                onClick={() => setOpenMilestones((prev) => ({ ...prev, [milestone.id]: !open }))}
                sx={{ display: 'flex', alignItems: 'center', gap: 1, width: '100%', border: 'none', bgcolor: 'transparent', color: 'text.primary', cursor: 'pointer', textAlign: 'left', fontFamily: 'inherit', fontSize: '14px', fontWeight: 600, p: 0 }}
              >
                <ExpandMoreIcon sx={{ fontSize: 20, transform: open ? 'none' : 'rotate(-90deg)' }} />
                <span>
                  {milestone.version} · {milestone.label}
                </span>
                <Typography component="span" sx={{ fontSize: '12px', color: 'text.secondary', fontWeight: 400 }}>
                  · {tickets.length} {tickets.length === 1 ? 'ticket' : 'tickets'}
                </Typography>
              </Box>
              {open && (
                <Box data-testid={`wizard-milestone-tickets-${milestone.id}`} sx={{ display: 'flex', flexDirection: 'column', gap: 0.75 }}>
                  {tickets.map(ticketRow)}
                </Box>
              )}
            </Box>
          );
        })}
      </Box>

      <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
        <Heading>The specification</Heading>
        <Box data-testid="wizard-prd-preview" sx={{ ...card, maxHeight: 260, overflowY: 'auto' }}>
          <MarkdownView source={plan.prd_markdown} variant="document" compact testId="wizard-prd-preview-text" />
        </Box>
      </Box>

      {budget && (
        <Box data-testid="plan-budget-proposal" sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Heading>Spending limit</Heading>
          <RadioGroup
            aria-label="Spending limit"
            value={p.capChoice}
            onChange={(e) => p.onCap(e.target.value as CapChoice, p.capAmount)}
            sx={{ gap: 1 }}
          >
            <Box sx={{ ...card, p: 1, pl: 1.5 }}>
              <FormControlLabel
                value="suggested"
                control={<Radio size="small" inputProps={{ 'data-testid': 'plan-cap-suggested' } as React.InputHTMLAttributes<HTMLInputElement>} />}
                label={
                  <Box>
                    <Typography sx={{ fontSize: '14px' }}>
                      <strong>Stop and ask me at {capText(budget.proposed_usd)}</strong> (suggested)
                    </Typography>
                    <Typography data-testid="plan-budget-rationale" sx={{ fontSize: '12px', color: 'text.secondary' }}>
                      A little above the estimate, so a normal build is not interrupted.{' '}
                      <MarkdownView source={budget.rationale} variant="inline" />
                    </Typography>
                  </Box>
                }
                sx={{ m: 0, alignItems: 'flex-start' }}
              />
            </Box>
            <Box sx={{ ...card, p: 1, pl: 1.5 }}>
              <FormControlLabel
                value="other"
                control={<Radio size="small" inputProps={{ 'data-testid': 'plan-cap-other' } as React.InputHTMLAttributes<HTMLInputElement>} />}
                label={<Typography sx={{ fontSize: '14px', fontWeight: 600 }}>A different amount</Typography>}
                sx={{ m: 0 }}
              />
              {p.capChoice === 'other' && (
                <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, pl: 4, pb: 0.5 }}>
                  <TextField
                    size="small"
                    value={p.capAmount}
                    onChange={(e) => p.onCap('other', e.target.value)}
                    error={p.capInvalid}
                    helperText={p.capInvalid ? 'Type an amount in dollars.' : undefined}
                    inputProps={{ 'data-testid': 'plan-budget-amount', inputMode: 'decimal', 'aria-label': 'Spending limit in dollars' }}
                    sx={{ width: 140 }}
                  />
                  <Typography sx={{ fontSize: '13px' }}>dollars</Typography>
                </Box>
              )}
            </Box>
            <Box sx={{ ...card, p: 1, pl: 1.5 }}>
              <FormControlLabel
                value="none"
                control={<Radio size="small" inputProps={{ 'data-testid': 'plan-cap-none' } as React.InputHTMLAttributes<HTMLInputElement>} />}
                label={<Typography sx={{ fontSize: '14px', fontWeight: 600 }}>No limit</Typography>}
                sx={{ m: 0 }}
              />
            </Box>
          </RadioGroup>
          <Typography data-testid="plan-budget-approved" sx={{ fontSize: '12px', color: 'text.secondary' }}>
            {p.capChoice === 'none'
              ? 'No spending limit will be set.'
              : p.capInvalid
                ? 'Type an amount to set the limit.'
                : `The build stops and asks you at ${capText(p.capChoice === 'suggested' ? budget.proposed_usd : Number(p.capAmount.replace(/^\$/, '')))}. You can change it any time in Settings.`}
          </Typography>
        </Box>
      )}

      {p.prerequisites && p.prerequisites.length > 0 && (
        <Box data-testid="wizard-prerequisites" sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <Heading>What this project needs on your computer</Heading>
          <Box sx={{ ...card, py: 0.5, display: 'flex', flexDirection: 'column' }}>
            {p.prerequisites.map((item) => (
              <Box
                key={item.name}
                data-testid={`wizard-prerequisite-${item.present ? 'ok' : 'missing'}`}
                sx={{ display: 'flex', gap: 1.5, alignItems: 'flex-start', py: 1 }}
              >
                {item.present ? (
                  <CheckCircleOutlineIcon sx={{ color: STATUS_VAR.ok.fg }} />
                ) : (
                  <ErrorOutlineIcon sx={{ color: STATUS_VAR.needsYou.fg }} />
                )}
                <Box>
                  <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
                    {item.name} {item.present ? 'is installed' : 'is missing'}
                  </Typography>
                  {!item.present && <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{item.install_hint}</Typography>}
                </Box>
              </Box>
            ))}
          </Box>
          {missing.length > 0 && (
            <Typography data-testid="wizard-prerequisites-missing-note" sx={{ fontSize: '12px', color: 'text.secondary' }}>
              You can create the project now: the tickets that need a missing tool wait for you, everything else is built meanwhile.
            </Typography>
          )}
        </Box>
      )}

      {p.suggestions > 0 && (
        <Box data-testid="wizard-tighten">
          <Button
            aria-expanded={p.tightenOpen}
            onClick={p.onTightenToggle}
            startIcon={<AutoAwesomeOutlinedIcon />}
            endIcon={<ExpandMoreIcon sx={{ transform: p.tightenOpen ? 'rotate(180deg)' : 'none' }} />}
            data-testid="wizard-tighten-toggle"
            sx={{ textTransform: 'none', px: 0 }}
          >
            Tighten the plan (optional, {p.suggestions} {p.suggestions === 1 ? 'suggestion' : 'suggestions'})
          </Button>
          <Collapse in={p.tightenOpen} unmountOnExit>
            <Box sx={{ pt: 1 }}>{p.tighten}</Box>
          </Collapse>
        </Box>
      )}
      {p.tightenDone && (
        <Typography data-testid="wizard-tighten-done" role="status" sx={{ fontSize: '13px', color: 'text.secondary' }}>
          Your answers were added to the plan.
        </Typography>
      )}
      {p.applyNote && (
        <Typography data-testid="wizard-suggestions-note" role="status" sx={{ fontSize: '13px', color: STATUS_VAR.needsYou.fg }}>
          Your answers are kept, but the planner could not write them into the tickets: {p.applyNote}
        </Typography>
      )}

      <Box
        data-testid="wizard-next-note"
        sx={{ p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.running.border, bgcolor: STATUS_VAR.running.bg }}
      >
        <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>What happens next</Typography>
        <Typography sx={{ fontSize: '13px' }}>
          {p.importMode
            ? 'PRISM adds its plan files to the project in one saved change of their own, then starts building. Your existing files are only changed by tickets, each on its own branch until it passes its checks.'
            : 'PRISM creates the folder and starts building straight away.'}{' '}
          You can close the window to the taskbar; it only interrupts you when it needs a decision.
        </Typography>
      </Box>

      {p.createError && (
        <Box data-testid="wizard-create-error" role="alert" sx={{ p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.error.border, bgcolor: STATUS_VAR.error.bg }}>
          <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
            {p.importMode ? 'The project could not be set up.' : 'The project could not be created.'} Your plan is kept.
          </Typography>
          <Box component="details">
            <summary style={{ cursor: 'pointer', fontSize: 13 }}>Details</summary>
            <Box component="code" sx={{ display: 'block', fontSize: '12px', whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}>
              {p.createError}
            </Box>
          </Box>
        </Box>
      )}
    </Box>
  );
};
