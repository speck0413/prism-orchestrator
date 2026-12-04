// "Add features": a three-step dialog (Describe, Planning, Review) that plans new work against a
// project's existing plan and adds it. Nothing in the project changes until the last step. The
// component stays mounted while the dialog is closed, so planning keeps running in the background
// and a kept draft comes back where it was.
import React from 'react';
import {
  Box,
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  IconButton,
  Typography,
} from '@mui/material';
import CloseIcon from '@mui/icons-material/Close';
import { BusyButton } from '../BusyButton';
import {
  applyProjectIncrement,
  cancelProjectIncrement,
  nextMilestoneVersion,
  onPlanProgress,
  planProjectIncrement,
  setRunCap,
} from '../../api/prismClient';
import type {
  ApplyIncrementResult,
  BudgetView,
  IncrementPlan,
  QueuedFeedbackItem,
  RunPhase,
  ScopeView,
  TicketDag,
} from '../../types/prism';
import { chosenCap, type CapChoice } from './CapRaise';
import { StepDescribe } from './StepDescribe';
import { focusField } from '../../markdown/MarkdownField';
import { StepPlanning } from './StepPlanning';
import { StepReview } from './StepReview';
import { clearDraft, loadDraft, saveDraft } from './useAddDraft';
import {
  EMPTY_TRACK,
  NO_ANSWERS,
  addProjectState,
  addedToast,
  buildRequest,
  capAdvice,
  costRange,
  decisionsFrom,
  formatClock,
  planBar,
  planStages,
  projectFacts,
  reviewFooter,
  splitWarnings,
  trackEvent,
  type PlanTrack,
  type ProposalAnswers,
} from './logic';

export interface AddedInfo {
  tickets: string[];
  version: string;
  mode: ApplyIncrementResult['mode'];
  runStarted: boolean;
  /** How many tickets were done before the work was added. */
  earlier: number;
  message: string;
  toast: string;
}

interface AddWizardProps {
  open: boolean;
  /** The dialog was closed (a draft or running planning is kept). */
  onClose: () => void;
  root: string;
  project: string;
  dag: TicketDag;
  phase: RunPhase | null;
  checkedVersion: string | null;
  feedbackQueue: QueuedFeedbackItem[];
  models: string[];
  defaultPlanning: string;
  defaultExecution: string;
  budget: BudgetView | null;
  specPath: string;
  onApplied: (info: AddedInfo) => void;
  /** Planning started (with when) or ended (null), for the status bar and the command. */
  onPlanningChange: (state: { startedAt: number } | null) => void;
  onNotice: (text: string) => void;
  onOpenSpending: () => void;
  /** The project's scopes, whether it is too large to plan whole, and a request to preselect one. */
  scopes?: ScopeView[];
  tooLarge?: boolean;
  scopeRequest?: { id: string; n: number } | null;
  /** "New scope…": the picker opens; the scope made comes back through `scopeRequest`. */
  onNewScope?: () => void;
}

type Step = 'describe' | 'planning' | 'review';
type PlanStatus = 'idle' | 'running' | 'done' | 'failed';
const STEPS: { id: Step; label: string }[] = [
  { id: 'describe', label: 'Describe' },
  { id: 'planning', label: 'Planning' },
  { id: 'review', label: 'Review' },
];

export const AddWizard: React.FC<AddWizardProps> = (props) => {
  const { root, project, dag, phase, feedbackQueue } = props;
  const [step, setStep] = React.useState<Step>('describe');
  const [description, setDescription] = React.useState('');
  const [constraints, setConstraints] = React.useState('');
  const [included, setIncluded] = React.useState<Set<string>>(new Set());
  const [planningModel, setPlanningModel] = React.useState('');
  const [executionModel, setExecutionModel] = React.useState('');
  const [descError, setDescError] = React.useState<string | null>(null);
  const [status, setStatus] = React.useState<PlanStatus>('idle');
  const [failure, setFailure] = React.useState<string | null>(null);
  const [plan, setPlan] = React.useState<IncrementPlan | null>(null);
  const [track, setTrack] = React.useState<PlanTrack>(EMPTY_TRACK);
  const [startedAt, setStartedAt] = React.useState(0);
  const [now, setNow] = React.useState(() => Date.now());
  const [capChoice, setCapChoice] = React.useState<CapChoice>({ kind: 'keep' });
  const [scopeId, setScopeId] = React.useState('');
  const [answers, setAnswers] = React.useState<ProposalAnswers>(NO_ANSWERS);
  const [applying, setApplying] = React.useState(false);
  const [applyError, setApplyError] = React.useState<string | null>(null);
  const [confirmClose, setConfirmClose] = React.useState(false);
  const reviewBtnRef = React.useRef<HTMLButtonElement>(null);
  const generation = React.useRef(0);
  const loadedRoot = React.useRef<string | null>(null);
  const { onPlanningChange } = props;

  const state = addProjectState(phase);
  const footer = reviewFooter(state);
  const waiting = feedbackQueue.filter((n) => n.status === 'queued');
  const version = nextMilestoneVersion(dag.milestones);

  // The draft of this project comes back when the dialog is for it; another project starts empty.
  React.useEffect(() => {
    if (loadedRoot.current === root) return;
    loadedRoot.current = root;
    generation.current += 1;
    const draft = loadDraft(root);
    setDescription(draft.description);
    setConstraints(draft.constraints);
    setIncluded(new Set(draft.included));
    setPlanningModel(draft.planningModel);
    setExecutionModel(draft.executionModel);
    setStep('describe');
    setStatus('idle');
    setPlan(null);
    setFailure(null);
    setDescError(null);
    setApplyError(null);
    setAnswers(NO_ANSWERS);
    setCapChoice({ kind: 'keep' });
    setScopeId('');
  }, [root]);

  // "Add features in this scope" and a scope just made arrive as a request.
  const scopeRequest = props.scopeRequest;
  React.useEffect(() => {
    if (scopeRequest) {
      setScopeId(scopeRequest.id);
      setStatus((s) => (s === 'done' ? 'idle' : s));
    }
  }, [scopeRequest]);

  const persist = (next: Partial<Parameters<typeof saveDraft>[1]>) => {
    saveDraft(root, {
      description,
      constraints,
      included: [...included],
      planningModel,
      executionModel,
      ...next,
    });
  };

  /** Changing what was asked makes a finished plan stale. */
  const invalidate = () => {
    if (status === 'done') {
      setStatus('idle');
      setPlan(null);
      setAnswers(NO_ANSWERS);
    }
  };

  React.useEffect(() => {
    onPlanningChange(status === 'running' ? { startedAt } : null);
  }, [status, startedAt, onPlanningChange]);

  React.useEffect(() => {
    if (status !== 'running') return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [status]);

  React.useEffect(() => {
    if (status === 'done' && step === 'planning' && props.open) reviewBtnRef.current?.focus();
  }, [status, step, props.open]);

  const startPlanning = async () => {
    if (description.trim() === '') {
      setDescError('Say what you want to add or change first.');
      focusField('add-describe-text');
      return;
    }
    if (status === 'done' && plan) {
      setStep('review');
      return;
    }
    setDescError(null);
    setApplyError(null);
    setFailure(null);
    setPlan(null);
    setTrack(EMPTY_TRACK);
    setStatus('running');
    setStep('planning');
    const t0 = Date.now();
    setStartedAt(t0);
    setNow(t0);
    const mine = ++generation.current;
    const request = buildRequest(
      description,
      constraints,
      waiting.filter((n) => included.has(n.id)),
      { planning: planningModel, execution: executionModel },
      scopeId || null,
    );
    let unsubscribe: () => void = () => undefined;
    try {
      unsubscribe = await onPlanProgress((event) => {
        if (generation.current === mine) setTrack((tr) => trackEvent(tr, event));
      });
      const result = await planProjectIncrement(request, root);
      if (generation.current !== mine) return;
      setPlan(result);
      const range = costRange(result);
      const advice = capAdvice(props.budget, range?.high ?? 0);
      setCapChoice(advice.kind === 'raise' ? { kind: 'raise' } : { kind: 'keep' });
      setAnswers(NO_ANSWERS);
      setStatus('done');
    } catch (err) {
      if (generation.current !== mine) return;
      setFailure(err instanceof Error ? err.message : String(err));
      setStatus('failed');
    } finally {
      unsubscribe();
    }
  };

  const cancelPlanning = () => {
    generation.current += 1;
    void cancelProjectIncrement().catch(() => undefined);
    setStatus('idle');
    setStep('describe');
    props.onNotice('Planning cancelled. Nothing was added.');
  };

  const discard = () => {
    if (status === 'running') {
      generation.current += 1;
      void cancelProjectIncrement().catch(() => undefined);
    }
    clearDraft(root);
    setDescription('');
    setConstraints('');
    setIncluded(new Set());
    setStatus('idle');
    setPlan(null);
    setFailure(null);
    setStep('describe');
    setConfirmClose(false);
    props.onClose();
  };

  const requestClose = () => {
    if (step === 'describe') {
      props.onClose();
      return;
    }
    setConfirmClose(true);
  };

  // Esc asks (past step 1) or closes, wherever focus is inside the page; a click outside does nothing.
  const closeRef = React.useRef(requestClose);
  closeRef.current = requestClose;
  React.useEffect(() => {
    if (!props.open || confirmClose) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && !document.querySelector('[role="presentation"].MuiPopover-root, .MuiMenu-root, [data-testid="scope-picker"]')) {
        closeRef.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [props.open, confirmClose]);

  const apply = async (start: boolean) => {
    if (!plan) return;
    setApplying(true);
    setApplyError(null);
    try {
      const advice = capAdvice(props.budget, costRange(plan)?.high ?? 0);
      const cap = chosenCap(advice, capChoice);
      if (cap !== null) await setRunCap(cap, root);
      const startRun = start && footer.startRun;
      const earlier = dag.tickets.filter((t) => t.status === 'verified').length;
      const result = await applyProjectIncrement(
        plan,
        decisionsFrom(plan, answers),
        startRun,
        root,
        [...included],
      );
      const toast = addedToast(plan.tickets.length, version, result.mode, result.run_started);
      clearDraft(root);
      setDescription('');
      setConstraints('');
      setIncluded(new Set());
      setStatus('idle');
      setPlan(null);
      setStep('describe');
      props.onApplied({
        tickets: plan.tickets.map((t) => t.id),
        version,
        mode: result.mode,
        runStarted: result.run_started,
        earlier,
        message: result.message,
        toast,
      });
    } catch (err) {
      setApplyError(err instanceof Error ? err.message : String(err));
    } finally {
      setApplying(false);
    }
  };

  const stepIndex = STEPS.findIndex((s) => s.id === step);
  const facts = projectFacts(dag, version);
  const finished = status === 'done';
  const stages = planStages(track, facts, finished);
  const bar = planBar(track, finished);
  const elapsed = formatClock((now - startedAt) / 1000);
  const blocked = plan ? splitWarnings(plan.warnings).blocking.length > 0 : false;
  const capInvalid =
    capChoice.kind === 'other' && plan
      ? chosenCap(capAdvice(props.budget, costRange(plan)?.high ?? 0), capChoice) === null
      : false;

  return (
    <>
      <Dialog
        open={props.open}
        disableEscapeKeyDown
        maxWidth={false}
        PaperProps={{
          'data-testid': 'add-wizard',
          role: 'dialog',
          sx: { width: 'min(860px, calc(100vw - 48px))', height: 'min(880px, calc(100vh - 32px))', maxHeight: 'calc(100vh - 32px)', m: 0 },
        } as object}
        aria-labelledby="add-wizard-title"
      >
        <DialogTitle id="add-wizard-title" sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
          <Box component="span" data-testid="add-wizard-title">
            Add to {project}
          </Box>
          <Typography component="span" data-testid="add-wizard-step" sx={{ fontSize: '12px', color: 'text.secondary', fontWeight: 400 }}>
            Step {stepIndex + 1} of 3
          </Typography>
          <Box sx={{ flex: 1 }} />
          <IconButton aria-label="Close" data-testid="add-wizard-close" onClick={requestClose} size="small">
            <CloseIcon />
          </IconButton>
        </DialogTitle>
        <Box component="ol" data-testid="add-stepper" sx={{ display: 'flex', gap: 3, listStyle: 'none', m: 0, px: 3, py: 1.5, borderBottom: 1, borderColor: 'divider' }}>
          {STEPS.map((s, i) => {
            const canGo = i < stepIndex && s.id !== 'planning' && status !== 'running';
            return (
              <li key={s.id} aria-current={s.id === step ? 'step' : undefined}>
                <Button
                  size="small"
                  disabled={!canGo}
                  data-testid={`add-step-${s.id}`}
                  onClick={() => canGo && setStep(s.id)}
                  sx={{ textTransform: 'none', fontWeight: s.id === step ? 700 : 400, color: 'text.primary', '&.Mui-disabled': { color: s.id === step ? 'text.primary' : 'text.secondary' } }}
                >
                  {i + 1}. {s.label}
                </Button>
              </li>
            );
          })}
        </Box>
        <DialogContent sx={{ flex: 1, minHeight: 0, overflowY: 'auto', py: 2.5 }}>
          {step === 'describe' && (
            <StepDescribe
              scopeChoice={
                (props.scopes?.length ?? 0) > 0 || props.tooLarge
                  ? {
                      scopes: props.scopes ?? [],
                      value: scopeId,
                      tooLarge: props.tooLarge === true,
                      onChange: (id) => {
                        setScopeId(id);
                        invalidate();
                      },
                      onNew: () => props.onNewScope?.(),
                    }
                  : null
              }
              project={project}
              state={state}
              done={dag.tickets.filter((t) => t.status === 'verified').length}
              checkedVersion={props.checkedVersion}
              description={description}
              constraints={constraints}
              error={descError}
              notes={waiting}
              included={included}
              root={root}
              planningModel={planningModel}
              executionModel={executionModel}
              defaultPlanning={props.defaultPlanning}
              defaultExecution={props.defaultExecution}
              onSubmit={() => void startPlanning()}
              onDescription={(v) => {
                setDescription(v);
                setDescError(null);
                invalidate();
                persist({ description: v });
              }}
              onConstraints={(v) => {
                setConstraints(v);
                invalidate();
                persist({ constraints: v });
              }}
              onToggleNote={(id) => {
                const next = new Set(included);
                if (next.has(id)) next.delete(id);
                else next.add(id);
                setIncluded(next);
                invalidate();
                persist({ included: [...next] });
              }}
              onToggleAll={() => {
                const all = waiting.every((n) => included.has(n.id));
                const next = all ? new Set<string>() : new Set(waiting.map((n) => n.id));
                setIncluded(next);
                invalidate();
                persist({ included: [...next] });
              }}
              onPlanningModel={(v) => {
                setPlanningModel(v);
                invalidate();
                persist({ planningModel: v });
              }}
              onExecutionModel={(v) => {
                setExecutionModel(v);
                invalidate();
                persist({ executionModel: v });
              }}
            />
          )}
          {step === 'planning' && (
            <StepPlanning
              project={project}
              building={state === 'building'}
              stages={stages}
              bar={bar}
              elapsed={elapsed}
              done={finished}
              failure={status === 'failed' ? (failure ?? 'Planning stopped.') : null}
              onCancel={cancelPlanning}
              onStartOver={() => {
                setStatus('idle');
                setStep('describe');
              }}
              onContinue={() => void startPlanning()}
            />
          )}
          {step === 'review' && plan && (
            <StepReview
              project={project}
              state={state}
              plan={plan}
              dag={dag}
              version={version}
              specPath={props.specPath}
              budget={props.budget}
              capChoice={capChoice}
              answers={answers}
              error={applyError}
              onCapChoice={setCapChoice}
              onAnswers={setAnswers}
              onSetCap={props.onOpenSpending}
              onPlanAgain={() => {
                setStatus('idle');
                setPlan(null);
                setStep('describe');
              }}
            />
          )}
        </DialogContent>
        <DialogActions sx={{ px: 3, py: 1.5, borderTop: 1, borderColor: 'divider', gap: 1 }}>
          {step === 'review' && footer.later && (
            <Button
              data-testid="add-later-btn"
              disabled={applying || blocked || capInvalid}
              onClick={() => void apply(false)}
              sx={{ textTransform: 'none' }}
            >
              {footer.later}
            </Button>
          )}
          <Box sx={{ flex: 1 }} />
          {step !== 'describe' && !(step === 'planning' && status === 'running') && (
            <Button
              data-testid="add-back-btn"
              disabled={applying}
              onClick={() => setStep('describe')}
              sx={{ textTransform: 'none' }}
            >
              Back
            </Button>
          )}
          {step === 'describe' && (
            <Button variant="contained" data-testid="add-plan-btn" onClick={() => void startPlanning()} sx={{ textTransform: 'none' }}>
              {status === 'done' ? 'Review the new work' : 'Plan it'}
            </Button>
          )}
          {step === 'planning' && (
            <Button
              variant="contained"
              data-testid="add-review-btn"
              ref={reviewBtnRef}
              disabled={!finished}
              onClick={() => setStep('review')}
              sx={{ textTransform: 'none' }}
            >
              Review the new work
            </Button>
          )}
          {step === 'review' && (
            <BusyButton
              variant="contained"
              data-testid="add-apply-btn"
              busy={applying}
              busyLabel="Adding…"
              disabled={blocked || capInvalid}
              onClick={() => void apply(true)}
              sx={{ textTransform: 'none' }}
            >
              {footer.primary}
            </BusyButton>
          )}
        </DialogActions>
      </Dialog>

      <Dialog
        open={props.open && confirmClose}
        onClose={() => setConfirmClose(false)}
        maxWidth="xs"
        fullWidth
        PaperProps={{ 'data-testid': 'add-close-confirm', role: 'alertdialog' } as object}
      >
        <DialogTitle>Close without adding?</DialogTitle>
        <DialogContent>
          <Typography sx={{ fontSize: '14px' }}>
            Nothing in {project} has changed yet. What you wrote{status === 'done' ? ' and the finished plan for it' : ''} can be kept for next time.
          </Typography>
        </DialogContent>
        <DialogActions sx={{ px: 3, pb: 2 }}>
          <Button color="error" data-testid="add-close-discard" onClick={discard} sx={{ textTransform: 'none', mr: 'auto' }}>
            Discard it
          </Button>
          <Button data-testid="add-close-back" onClick={() => setConfirmClose(false)} sx={{ textTransform: 'none' }}>
            Go back
          </Button>
          <Button
            variant="contained"
            data-testid="add-close-keep"
            onClick={() => {
              setConfirmClose(false);
              props.onClose();
              if (status === 'running') props.onNotice('Kept. Planning carries on in the background.');
            }}
            sx={{ textTransform: 'none' }}
          >
            Keep it and close
          </Button>
        </DialogActions>
      </Dialog>
    </>
  );
};
