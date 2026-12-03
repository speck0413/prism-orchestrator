// Step 3 of "Add features": what is about to be added, in the order a person decides on it.
import React from 'react';
import { Box, Button, Chip, Collapse, Popover, Typography } from '@mui/material';
import ScheduleOutlinedIcon from '@mui/icons-material/ScheduleOutlined';
import AutoAwesomeOutlinedIcon from '@mui/icons-material/AutoAwesomeOutlined';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import WarningAmberOutlinedIcon from '@mui/icons-material/WarningAmberOutlined';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import { STATUS_VAR } from '../../theme/tokens';
import type { BudgetView, IncrementPlan, Ticket, TicketDag } from '../../types/prism';
import { CapRaise, type CapChoice } from './CapRaise';
import { NewTicketRow } from './NewTicketRow';
import { MarkdownView } from '../../markdown/MarkdownView';
import { plainText } from '../../markdown/plainText';
import {
  capAdvice,
  costRange,
  splitWarnings,
  usdRange,
  type AddProjectState,
  type ProposalAnswers,
} from './logic';

interface StepReviewProps {
  project: string;
  state: AddProjectState;
  plan: IncrementPlan;
  dag: TicketDag;
  version: string;
  specPath: string;
  budget: BudgetView | null;
  capChoice: CapChoice;
  answers: ProposalAnswers;
  error: string | null;
  onCapChoice: (c: CapChoice) => void;
  onAnswers: (a: ProposalAnswers) => void;
  onSetCap: () => void;
  onPlanAgain: () => void;
  onReadSpec?: () => void;
}

const Section: React.FC<{ title: string; children: React.ReactNode; testId?: string }> = ({ title, children, testId }) => (
  <Box data-testid={testId} sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
    <Typography component="h4" sx={{ fontSize: '13px', fontWeight: 600, m: 0 }}>
      {title}
    </Typography>
    {children}
  </Box>
);

export const StepReview: React.FC<StepReviewProps> = (p) => {
  const [popover, setPopover] = React.useState<{ el: HTMLElement; ticket: Ticket } | null>(null);
  const [tighten, setTighten] = React.useState(false);
  const existing = React.useMemo(() => new Map(p.dag.tickets.map((t) => [t.id, t])), [p.dag.tickets]);
  const versionOf = (id: string | null) => p.dag.milestones.find((m) => m.id === id)?.version ?? null;
  const newIds = new Set(p.plan.tickets.map((t) => t.id));
  const waits = new Map<string, string[]>();
  for (const pre of p.plan.prerequisite_for ?? []) {
    const target = existing.get(pre.target);
    const label = target ? `${target.id} ${target.title}` : pre.target;
    waits.set(pre.new_ticket, [...(waits.get(pre.new_ticket) ?? []), label]);
  }
  const range = costRange(p.plan);
  const { blocking, notes } = splitWarnings(p.plan.warnings);
  const building = p.state === 'building';
  const proposals = p.plan.proposals ?? { checks: [], questions: [] };
  const suggestions = proposals.checks.length + proposals.questions.length;
  const advice = capAdvice(p.budget, range?.high ?? 0);
  const done = p.dag.tickets.filter((t) => t.status === 'verified').length;
  const next =
    p.state === 'finished'
      ? 'The new tickets appear in To do. Everything already done stays done; the project goes from Finished back to building.'
      : building
        ? 'The new tickets appear in To do at the next safe point and the build picks them up in order.'
        : 'The new tickets appear in To do. Everything already done stays done.';

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 2.5 }}>
      {building && (
        <Box
          data-testid="add-safe-point"
          sx={{ display: 'flex', gap: 1.5, p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.running.border, bgcolor: STATUS_VAR.running.bg }}
        >
          <ScheduleOutlinedIcon sx={{ color: STATUS_VAR.running.fg }} />
          <Typography sx={{ fontSize: '14px' }}>
            <strong>{p.project} is building right now.</strong> This work is added at the next safe point: as soon as the
            steps in progress hand over. Nothing that is running is interrupted or redone.
          </Typography>
        </Box>
      )}

      <Box
        data-testid="add-review-stats"
        sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: 2, p: 1.5, border: 1, borderColor: 'divider', borderRadius: 1 }}
      >
        <Box>
          <Typography data-testid="add-stat-tickets" sx={{ fontSize: '20px', fontWeight: 700 }}>
            {p.plan.tickets.length}
          </Typography>
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>new {p.plan.tickets.length === 1 ? 'ticket' : 'tickets'}</Typography>
        </Box>
        <Box>
          <Typography data-testid="add-stat-version" sx={{ fontSize: '20px', fontWeight: 700 }}>
            {p.version}
          </Typography>
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>new milestone</Typography>
        </Box>
        {range && (
          <Box>
            <Typography data-testid="add-stat-cost" sx={{ fontSize: '20px', fontWeight: 700 }}>
              {usdRange(range)}
            </Typography>
            <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>estimated cost of this work</Typography>
          </Box>
        )}
      </Box>

      {blocking.length > 0 && (
        <Box
          data-testid="add-blocking"
          role="alert"
          sx={{ display: 'flex', gap: 1.5, p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.error.border, bgcolor: STATUS_VAR.error.bg }}
        >
          <ErrorOutlineIcon sx={{ color: STATUS_VAR.error.fg }} />
          <Box sx={{ flex: 1 }}>
            <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>This plan cannot be added as it is</Typography>
            {blocking.map((w, i) => (
              <Typography key={i} sx={{ fontSize: '14px' }}>
                {w.subject !== 'plan' ? `${w.subject}: ` : ''}
                {w.message}
              </Typography>
            ))}
            <Button size="small" data-testid="add-plan-again" onClick={p.onPlanAgain} sx={{ textTransform: 'none', mt: 0.5 }}>
              Plan it again
            </Button>
          </Box>
        </Box>
      )}
      {notes.length > 0 && (
        <Box
          data-testid="add-warnings"
          sx={{ display: 'flex', gap: 1.5, p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.needsYou.border, bgcolor: STATUS_VAR.needsYou.bg }}
        >
          <WarningAmberOutlinedIcon sx={{ color: STATUS_VAR.needsYou.fg }} />
          <Box>
            <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
              {notes.length} {notes.length === 1 ? 'thing' : 'things'} to look at
            </Typography>
            {notes.map((w, i) => (
              <Typography key={i} sx={{ fontSize: '14px' }}>
                {w.message}
              </Typography>
            ))}
          </Box>
        </Box>
      )}

      <Box data-testid="add-milestone" sx={{ border: 1, borderColor: 'divider', borderRadius: 1, px: 2, pt: 1.5, pb: 0.5 }}>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap', pb: 1 }}>
          <Typography component="h3" data-testid="add-milestone-title" sx={{ fontSize: '16px', fontWeight: 600, m: 0 }}>
            {p.version} · {p.plan.milestone_label}
          </Typography>
          <Chip size="small" color="info" label="New milestone" />
          <Box sx={{ flex: 1 }} />
          <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>Tried in the real app when its tickets are done</Typography>
        </Box>
        {p.plan.tickets.map((t) => (
          <NewTicketRow
            key={t.id}
            ticket={t}
            existing={existing}
            versionOf={versionOf}
            newIds={newIds}
            waitsFor={waits.get(t.id) ?? []}
            onOpenTicket={(el, ticket) => setPopover({ el, ticket })}
          />
        ))}
      </Box>
      <Popover
        open={popover !== null}
        anchorEl={popover?.el}
        onClose={() => setPopover(null)}
        slotProps={{ paper: { 'data-testid': 'add-ticket-popover', sx: { p: 2, maxWidth: 360 } } as object }}
      >
        {popover && (
          <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
            <Typography sx={{ fontSize: '14px', fontWeight: 700 }}>
              {popover.ticket.id} {popover.ticket.title}
            </Typography>
            <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
              {popover.ticket.status === 'verified' ? 'Done' : 'Not done yet'}
              {versionOf(popover.ticket.milestone_id) ? `, part of ${versionOf(popover.ticket.milestone_id)}` : ''}
            </Typography>
            <MarkdownView source={popover.ticket.description} variant="message" compact testId="add-popover-description" />
          </Box>
        )}
      </Popover>

      <Section title="What is added to the specification">
        <Box data-testid="add-spec" sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 2 }}>
          <MarkdownView source={`## ${p.version}: ${plainText(p.plan.milestone_label)}\n\n${p.plan.spec_addendum}`} variant="document" compact testId="add-spec-text" />
        </Box>
        <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
          Added as a new section at the end of {p.specPath}. Nothing already written there is changed.
          {p.onReadSpec && (
            <>
              {' '}
              <Button size="small" onClick={p.onReadSpec} sx={{ textTransform: 'none', p: 0, minWidth: 0, fontSize: '12px' }}>
                Read the full specification
              </Button>
            </>
          )}
        </Typography>
      </Section>

      <Section title="Spending cap">
        <CapRaise advice={advice} range={range} choice={p.capChoice} onChoice={p.onCapChoice} onSetCap={p.onSetCap} />
      </Section>

      {suggestions > 0 && (
        <Box data-testid="add-tighten">
          <Button
            aria-expanded={tighten}
            onClick={() => setTighten((v) => !v)}
            startIcon={<AutoAwesomeOutlinedIcon />}
            endIcon={<ExpandMoreIcon sx={{ transform: tighten ? 'rotate(180deg)' : 'none' }} />}
            data-testid="add-tighten-toggle"
            sx={{ textTransform: 'none', px: 0 }}
          >
            Tighten the plan (optional, {suggestions} {suggestions === 1 ? 'suggestion' : 'suggestions'})
          </Button>
          <Collapse in={tighten} unmountOnExit>
            <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1.5, pt: 1 }}>
              {proposals.checks.map((c, i) => {
                const on = p.answers.checks.has(i);
                return (
                  <Box key={`c${i}`} data-testid={`add-check-${i}`} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5 }}>
                    <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>{c.text}</Typography>
                    <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{c.why}</Typography>
                    <Button
                      size="small"
                      variant={on ? 'contained' : 'outlined'}
                      aria-pressed={on}
                      data-testid={`add-check-${i}-toggle`}
                      onClick={() => {
                        const checks = new Set(p.answers.checks);
                        if (on) checks.delete(i);
                        else checks.add(i);
                        p.onAnswers({ ...p.answers, checks, touched: true });
                      }}
                      sx={{ textTransform: 'none', mt: 1 }}
                    >
                      {on ? 'Added as a check' : 'Add as a check'}
                    </Button>
                  </Box>
                );
              })}
              {proposals.questions.map((q, i) => (
                <Box key={`q${i}`} data-testid={`add-question-${i}`} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5 }}>
                  <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>{q.question}</Typography>
                  <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', mt: 1 }}>
                    {q.options.map((o) => (
                      <Button
                        key={o}
                        size="small"
                        variant={p.answers.answers[i] === o ? 'contained' : 'outlined'}
                        aria-pressed={p.answers.answers[i] === o}
                        data-testid={`add-question-${i}-option`}
                        onClick={() => p.onAnswers({ ...p.answers, answers: { ...p.answers.answers, [i]: o }, touched: true })}
                        sx={{ textTransform: 'none' }}
                      >
                        {o}
                      </Button>
                    ))}
                    <Button
                      size="small"
                      data-testid={`add-question-${i}-skip`}
                      onClick={() => {
                        const answers = { ...p.answers.answers };
                        delete answers[i];
                        p.onAnswers({ ...p.answers, answers, touched: true });
                      }}
                      sx={{ textTransform: 'none' }}
                    >
                      Skip
                    </Button>
                  </Box>
                </Box>
              ))}
            </Box>
          </Collapse>
        </Box>
      )}

      <Box data-testid="add-next" sx={{ p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.running.border, bgcolor: STATUS_VAR.running.bg }}>
        <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>What happens next</Typography>
        <Typography sx={{ fontSize: '12px' }}>
          {next} The plan and the specification are saved as one change you can see in Changes and logs. {done} earlier{' '}
          {done === 1 ? 'ticket stays' : 'tickets stay'} done.
        </Typography>
      </Box>

      {p.error && (
        <Box data-testid="add-error" role="alert" sx={{ p: 1.5, borderRadius: 1, border: 1, borderColor: STATUS_VAR.error.border, bgcolor: STATUS_VAR.error.bg }}>
          <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>The new work could not be added. Nothing in {p.project} was changed.</Typography>
          <Box component="details">
            <summary style={{ cursor: 'pointer', fontSize: 13 }}>Details</summary>
            <Box component="code" sx={{ display: 'block', fontSize: '12px', whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}>
              {p.error}
            </Box>
          </Box>
        </Box>
      )}
    </Box>
  );
};
