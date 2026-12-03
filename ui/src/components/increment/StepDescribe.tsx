// Step 1 of "Add features": what to add, what it must or must not do, the notes already waiting
// for the planner, and (closed) who plans and builds it.
import React from 'react';
import {
  Box,
  Button,
  Chip,
  Collapse,
  MenuItem,
  Select,
  TextField,
  Typography,
} from '@mui/material';
import CheckIcon from '@mui/icons-material/Check';
import AddIcon from '@mui/icons-material/Add';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import InfoOutlinedIcon from '@mui/icons-material/InfoOutlined';
import ScheduleOutlinedIcon from '@mui/icons-material/ScheduleOutlined';
import { STATUS_VAR } from '../../theme/tokens';
import type { QueuedFeedbackItem } from '../../types/prism';
import type { AddProjectState } from './logic';
import { stateBanner } from './logic';

interface StepDescribeProps {
  project: string;
  state: AddProjectState;
  done: number;
  checkedVersion: string | null;
  description: string;
  constraints: string;
  error: string | null;
  notes: QueuedFeedbackItem[];
  included: Set<string>;
  models: string[];
  planningModel: string;
  executionModel: string;
  defaultPlanning: string;
  defaultExecution: string;
  descriptionRef: React.RefObject<HTMLTextAreaElement>;
  onDescription: (v: string) => void;
  onConstraints: (v: string) => void;
  onToggleNote: (id: string) => void;
  onToggleAll: () => void;
  onPlanningModel: (v: string) => void;
  onExecutionModel: (v: string) => void;
}

function noteSource(n: QueuedFeedbackItem): string {
  return n.ticket_id ? `Your note on ${n.ticket_id}` : 'Your note';
}

const ModelSelect: React.FC<{
  testId: string;
  label: string;
  value: string;
  fallback: string;
  models: string[];
  onChange: (v: string) => void;
}> = ({ testId, label, value, fallback, models, onChange }) => (
  <Box sx={{ display: 'flex', flexDirection: 'column', gap: 0.5, minWidth: 0 }}>
    <Typography component="label" id={`${testId}-label`} sx={{ fontSize: '13px', fontWeight: 600 }}>
      {label}
    </Typography>
    <Select
      size="small"
      value={value}
      displayEmpty
      onChange={(e) => onChange(String(e.target.value))}
      data-testid={testId}
      inputProps={{ 'aria-labelledby': `${testId}-label` }}
      renderValue={(v) => (v ? String(v) : `Same as the project (${fallback})`)}
      sx={{ fontSize: '13px' }}
    >
      <MenuItem value="" sx={{ fontSize: '13px' }}>
        Same as the project ({fallback})
      </MenuItem>
      {(value && !models.includes(value) ? [value, ...models] : models).map((m) => (
        <MenuItem key={m} value={m} sx={{ fontSize: '13px' }}>
          {m}
        </MenuItem>
      ))}
    </Select>
  </Box>
);

export const StepDescribe: React.FC<StepDescribeProps> = (p) => {
  const [open, setOpen] = React.useState(false);
  const banner = stateBanner(p.state, p.project, p.done, p.checkedVersion);
  const running = p.state === 'building';
  const tone = running ? STATUS_VAR.running : STATUS_VAR.waiting;
  const allIn = p.notes.length > 0 && p.notes.every((n) => p.included.has(n.id));
  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 2.5 }}>
      <Box
        data-testid="add-state-banner"
        data-state={p.state}
        sx={{ display: 'flex', gap: 1.5, p: 1.5, borderRadius: 1, border: 1, borderColor: tone.border, bgcolor: tone.bg, color: 'text.primary' }}
      >
        {running ? <ScheduleOutlinedIcon sx={{ color: tone.fg }} /> : <InfoOutlinedIcon sx={{ color: tone.fg }} />}
        <Typography sx={{ fontSize: '14px' }}>
          <strong>{banner.strong}</strong>
          {banner.rest}
        </Typography>
      </Box>

      <Box>
        <TextField
          label="What do you want to add or change?"
          required
          multiline
          minRows={4}
          fullWidth
          value={p.description}
          onChange={(e) => p.onDescription(e.target.value)}
          inputRef={p.descriptionRef}
          error={p.error !== null}
          helperText={p.error ?? 'Plain sentences are enough. One piece of work at a time plans best.'}
          inputProps={{ 'data-testid': 'add-describe-text', 'aria-describedby': 'add-describe-help' }}
          FormHelperTextProps={{ id: 'add-describe-help', role: p.error ? 'alert' : undefined, ...({ 'data-testid': 'add-describe-error' } as object) }}
        />
      </Box>

      <TextField
        label="Anything it must or must not do? (optional)"
        multiline
        minRows={2}
        fullWidth
        value={p.constraints}
        onChange={(e) => p.onConstraints(e.target.value)}
        inputProps={{ 'data-testid': 'add-describe-constraints' }}
      />

      <Box data-testid="add-notes" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>Notes already waiting for the planner</Typography>
          <Chip size="small" label={p.notes.length} data-testid="add-notes-count" />
          <Box sx={{ flex: 1 }} />
          {p.notes.length > 0 && (
            <Button size="small" data-testid="add-notes-all" onClick={p.onToggleAll} sx={{ textTransform: 'none' }}>
              {allIn ? 'Include none' : 'Include all'}
            </Button>
          )}
        </Box>
        {p.notes.map((n) => {
          const on = p.included.has(n.id);
          return (
            <Box
              key={n.id}
              data-testid={`add-note-row-${n.id}`}
              sx={{ display: 'flex', alignItems: 'center', gap: 1.5, p: 1, border: 1, borderColor: on ? STATUS_VAR.ok.border : 'divider', borderRadius: 1, bgcolor: on ? STATUS_VAR.ok.bg : 'transparent' }}
            >
              <Box sx={{ flex: 1, minWidth: 0 }}>
                <Typography sx={{ fontSize: '14px' }}>{n.message}</Typography>
                <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>{noteSource(n)}</Typography>
              </Box>
              <Button
                size="small"
                variant={on ? 'contained' : 'outlined'}
                data-testid={`add-note-${n.id}`}
                aria-pressed={on}
                startIcon={on ? <CheckIcon /> : <AddIcon />}
                onClick={() => p.onToggleNote(n.id)}
                sx={{ textTransform: 'none', flex: 'none' }}
              >
                {on ? 'Included' : 'Include'}
              </Button>
            </Box>
          );
        })}
        <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
          {p.notes.length === 0
            ? 'None. Notes you leave for the planner on the board show up here.'
            : 'An included note is planned as part of this work and leaves the waiting list. The others stay where they are.'}
        </Typography>
      </Box>

      <Box>
        <Button
          data-testid="add-models-toggle"
          aria-expanded={open}
          aria-controls="add-models"
          onClick={() => setOpen((o) => !o)}
          endIcon={<ExpandMoreIcon sx={{ transform: open ? 'rotate(180deg)' : 'none' }} />}
          sx={{ textTransform: 'none', px: 0 }}
        >
          Who plans and builds it
        </Button>
        <Collapse in={open} unmountOnExit>
          <Box id="add-models" data-testid="add-models" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5, pt: 1 }}>
            <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
              Same as the rest of this project unless you change it here.
            </Typography>
            <Box sx={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 2 }}>
              <ModelSelect testId="add-planning-model" label="Plans and reviews" value={p.planningModel} fallback={p.defaultPlanning} models={p.models} onChange={p.onPlanningModel} />
              <ModelSelect testId="add-execution-model" label="Writes the code" value={p.executionModel} fallback={p.defaultExecution} models={p.models} onChange={p.onExecutionModel} />
            </Box>
          </Box>
        </Collapse>
      </Box>
    </Box>
  );
};
