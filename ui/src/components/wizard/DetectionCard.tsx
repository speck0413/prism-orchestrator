// "This looks like a <kind> project": the wizard's suggestion of a flow from what the folder holds.
// High confidence: one click uses the flow. Medium: the same, with the runner-up beside it. Low: it
// asks, with the top guesses and their reasons and nothing chosen. A flow that needs a pack that is
// not installed is said plainly, and the wizard continues with the default flow. Nothing is applied
// until a person presses Use or picks a flow.
import { useState } from 'react';
import { Box, Button, MenuItem, Select, Typography } from '@mui/material';
import type { FacetTokens } from '../../theme/facetTheme';
import type {
  DetectionCandidate,
  PackState,
  ProjectDetection,
  ProjectKind,
  WorkflowSummary,
} from '../../types/prism';

/** The flow the wizard uses when nothing is chosen. */
export const DEFAULT_FLOW = 'prism-e2e';

const KIND_WORDS: Record<ProjectKind, string> = {
  web_app: 'web app',
  desktop_app: 'desktop app',
  tui_app: 'terminal UI',
  cli: 'command-line',
  library: 'library',
  embedded_firmware: 'embedded firmware',
  kernel_subsystem: 'kernel subsystem',
  rtl: 'RTL (SystemVerilog)',
  pcb: 'PCB',
  cad3d: '3D model',
  unknown: 'unknown',
};

const NOTE_WORDS: Record<string, string> = {
  'detect/hdl-target': 'The sv pack targets SystemVerilog for ASIC; VHDL and FPGA projects get its static checks only.',
  'detect/pack-not-available': 'There is no pack for this kind of project yet; PRISM can still plan the scripts and documents in it.',
  'detect/needs-scope': 'This is a very large source tree. Choose a scope before planning.',
};

export function kindWords(kind: ProjectKind): string {
  return KIND_WORDS[kind] ?? kind;
}

function reasonsLine(c: DetectionCandidate, n = 3): string {
  return c.reasons
    .slice(0, n)
    .map((r) => r.text)
    .join('; ');
}

/** What the card says and offers, worked out from the detection and the flows on offer. */
export interface DetectionView {
  /** `use`: a flow can be used now. `blocked`: the flow needs a pack that is not usable. `ask`: not sure. */
  mode: 'use' | 'blocked' | 'ask';
  kindWords: string;
  why: string;
  flowId: string;
  flowName: string;
  /** Why the flow cannot be used (mode `blocked`). */
  blockedWhy: string;
  runnerUp: { kind: string; why: string } | null;
  candidates: { kind: ProjectKind; words: string; why: string }[];
  note: string | null;
}

function packWords(pack: string, state: PackState): string {
  switch (state) {
    case 'needs_approval':
      return `the ${pack} pack is installed but needs your approval first`;
    case 'not_available_yet':
      return `there is no ${pack} pack yet`;
    default:
      return `the ${pack} pack is not installed`;
  }
}

/** Null when nothing is known (an unknown kind: the project is treated as a new one). */
export function describeDetection(d: ProjectDetection | undefined, workflows: WorkflowSummary[]): DetectionView | null {
  if (!d || d.kind === 'unknown') return null;
  const nameOf = (id: string) => workflows.find((w) => w.id === id)?.name ?? id;
  const first = d.candidates[0];
  const base = {
    kindWords: kindWords(d.kind),
    why: first ? reasonsLine(first) : '',
    flowId: '',
    flowName: '',
    blockedWhy: '',
    runnerUp: null as DetectionView['runnerUp'],
    candidates: d.candidates.map((c) => ({ kind: c.kind, words: kindWords(c.kind), why: reasonsLine(c) })),
    note: d.recommendation?.note ? (NOTE_WORDS[d.recommendation.note] ?? null) : null,
  };
  const rec = d.recommendation;
  if (!rec) return { ...base, mode: 'ask' };
  const second = d.candidates[1];
  const runnerUp =
    d.confidence === 'medium'
      ? second
        ? { kind: kindWords(second.kind), why: reasonsLine(second, 2) }
        : d.secondary[0]
          ? { kind: kindWords(d.secondary[0]), why: '' }
          : null
      : null;
  const usablePack = rec.pack_state === 'not_needed' || rec.pack_state === 'installed';
  if (!rec.flow) {
    const why = rec.pack ? packWords(rec.pack, rec.pack_state) : 'there is no flow for it yet';
    return { ...base, mode: 'blocked', blockedWhy: `${why[0].toUpperCase()}${why.slice(1)}`, runnerUp };
  }
  if (!usablePack) {
    return {
      ...base,
      mode: 'blocked',
      flowId: rec.flow,
      flowName: nameOf(rec.flow),
      blockedWhy: `The flow for it (${rec.flow}) needs a pack, and ${packWords(rec.pack ?? '', rec.pack_state)}`,
      runnerUp,
    };
  }
  if (!workflows.some((w) => w.id === rec.flow)) {
    return {
      ...base,
      mode: 'blocked',
      flowId: rec.flow,
      flowName: rec.flow,
      blockedWhy: `The flow for it (${rec.flow}) is not available in this project`,
      runnerUp,
    };
  }
  return { ...base, mode: 'use', flowId: rec.flow, flowName: nameOf(rec.flow), runnerUp };
}

interface Props {
  tokens: FacetTokens;
  detection: ProjectDetection | undefined;
  workflows: WorkflowSummary[];
  workflowId: string;
  onWorkflow: (id: string) => void;
}

export function DetectionCard({ tokens, detection, workflows, workflowId, onWorkflow }: Props) {
  const view = describeDetection(detection, workflows);
  const [used, setUsed] = useState(false);
  const [changing, setChanging] = useState(false);
  if (!view) return null;
  const defaultName = workflows.find((w) => w.id === DEFAULT_FLOW)?.name ?? DEFAULT_FLOW;
  const help = { fontSize: '12px', color: tokens.textMuted };
  const picker = (
    <Select
      size="small"
      value={workflowId}
      onChange={(e) => {
        setUsed(false);
        onWorkflow(String(e.target.value));
      }}
      data-testid="wizard-detect-flow"
      sx={{ fontSize: '14px', minWidth: 260 }}
    >
      {(workflows.length > 0 ? workflows : [{ id: DEFAULT_FLOW, name: defaultName } as WorkflowSummary]).map((w) => (
        <MenuItem key={w.id} value={w.id} data-testid={`wizard-detect-flow-${w.id}`} sx={{ fontSize: '14px' }}>
          {w.name}
        </MenuItem>
      ))}
    </Select>
  );
  const usedNow = used && workflowId === view.flowId;
  return (
    <Box
      data-testid="wizard-detect"
      data-mode={view.mode}
      data-confidence={detection?.confidence}
      sx={{
        p: 2,
        border: `1px solid ${tokens.border}`,
        borderRadius: '3px',
        display: 'flex',
        flexDirection: 'column',
        gap: 0.75,
      }}
    >
      {view.mode === 'ask' ? (
        <>
          <Typography data-testid="wizard-detect-line" sx={{ fontSize: '13px', fontWeight: 700 }}>
            PRISM cannot tell what kind of project this is. Which one is closest?
          </Typography>
          <Box component="ul" data-testid="wizard-detect-candidates" sx={{ m: 0, pl: 2.5 }}>
            {view.candidates.map((c) => (
              <li key={c.kind} data-testid={`wizard-detect-candidate-${c.kind}`}>
                <Typography sx={{ fontSize: '13px' }}>
                  <strong>{c.words}</strong>
                  {c.why ? `: ${c.why}` : ''}
                </Typography>
              </li>
            ))}
          </Box>
          <Typography sx={help}>
            Nothing is chosen for you. Pick how work flows, or keep {defaultName}.
          </Typography>
          {picker}
        </>
      ) : (
        <>
          <Typography data-testid="wizard-detect-line" sx={{ fontSize: '13px' }}>
            <strong>This looks like {/^(RTL|[aeiou])/.test(view.kindWords) ? 'an' : 'a'} {view.kindWords} project</strong>
            {view.why ? ` (${view.why})` : ''}.
            {view.mode === 'use' ? ` Suggested flow: ${view.flowName} (${view.flowId}).` : ''}
          </Typography>
          {view.mode === 'blocked' && (
            <Typography data-testid="wizard-detect-blocked" sx={{ fontSize: '13px' }}>
              {view.blockedWhy}, so PRISM will continue with the default flow ({defaultName}).
            </Typography>
          )}
          {view.runnerUp && (
            <Typography data-testid="wizard-detect-runner-up" sx={help}>
              It could also be a {view.runnerUp.kind} project{view.runnerUp.why ? ` (${view.runnerUp.why})` : ''}.
            </Typography>
          )}
          {view.note && (
            <Typography data-testid="wizard-detect-note" sx={help}>
              {view.note}
            </Typography>
          )}
          <Box sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
            {view.mode === 'use' && !usedNow && (
              <Button
                size="small"
                variant="contained"
                data-testid="wizard-detect-use"
                onClick={() => {
                  onWorkflow(view.flowId);
                  setUsed(true);
                  setChanging(false);
                }}
              >
                Use {view.flowName}
              </Button>
            )}
            {usedNow && (
              <Typography data-testid="wizard-detect-used" sx={{ fontSize: '13px', fontWeight: 600 }}>
                Using {view.flowName}.
              </Typography>
            )}
            {!changing && (
              <Button size="small" data-testid="wizard-detect-change" onClick={() => setChanging(true)}>
                Change
              </Button>
            )}
          </Box>
          {changing && picker}
        </>
      )}
    </Box>
  );
}
