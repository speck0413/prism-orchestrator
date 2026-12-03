import { MarkdownView } from '../markdown/MarkdownView';
import { plainText } from '../markdown/plainText';
import React, { useState } from 'react';
import { Box, Button, Checkbox, FormControlLabel, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { EdgeQuestion, RewriteSuggestion } from '../types/prism';

/** Most items one card shows; a longer list continues on the next card. */
export const ITEMS_PER_CARD = 3;
/** Most checks "How we'll know it works" holds. */
export const MAX_CHECKS = 5;

const FIELD_LABELS: Record<string, string> = {
  target_user: 'Who it is for',
  core_workflows: 'What it must do',
  constraints: 'Limits and what it must not do',
};

interface FrameProps {
  tokens: FacetTokens;
  testId: string;
  title: string;
  progress?: string;
  skipSuggestions: boolean;
  onSkipChange: (skip: boolean) => void;
  children: React.ReactNode;
}

/** The common frame of a suggestion card: a title, the content and the persistent expert switch. */
const CardFrame: React.FC<FrameProps> = ({
  tokens,
  testId,
  title,
  progress,
  skipSuggestions,
  onSkipChange,
  children,
}) => (
  <Box
    data-testid={testId}
    sx={{
      p: 2,
      border: `1px solid ${tokens.accent}`,
      borderRadius: '3px',
      display: 'flex',
      flexDirection: 'column',
      gap: 1.25,
    }}
  >
    <Box sx={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', gap: 1 }}>
      <Typography sx={{ fontSize: '14px', fontWeight: 700 }}>{title}</Typography>
      {progress && (
        <Typography data-testid="wizard-card-progress" sx={{ fontSize: '12px', color: tokens.textMuted }}>
          {progress}
        </Typography>
      )}
    </Box>
    {children}
    <SkipSuggestionsToggle tokens={tokens} value={skipSuggestions} onChange={onSkipChange} />
  </Box>
);

interface ToggleProps {
  tokens: FacetTokens;
  value: boolean;
  onChange: (skip: boolean) => void;
}

/** "Skip suggestions": for people who know what they want to specify. Remembered between sessions. */
export const SkipSuggestionsToggle: React.FC<ToggleProps> = ({ tokens, value, onChange }) => (
  <Box>
    <FormControlLabel
      sx={{ m: 0 }}
      control={
        <Checkbox
          size="small"
          checked={value}
          onChange={(e) => onChange(e.target.checked)}
          inputProps={{ 'data-testid': 'wizard-skip-suggestions' } as React.InputHTMLAttributes<HTMLInputElement>}
        />
      }
      label={<Typography sx={{ fontSize: '12px' }}>Skip suggestions</Typography>}
    />
    <Typography sx={{ fontSize: '12px', color: tokens.textMuted, ml: 4 }}>
      Turns the questions and checks off for good. You can switch them back on in Settings.
    </Typography>
  </Box>
);

interface RewriteCardProps {
  tokens: FacetTokens;
  suggestion: RewriteSuggestion;
  index: number;
  total: number;
  skipSuggestions: boolean;
  onSkipChange: (skip: boolean) => void;
  /** The person chose (or wrote) the sharper words. */
  onChoose: (text: string) => void;
  /** "I'll describe it myself": the answer stays as it is. */
  onKeep: () => void;
}

/** A vague answer next to up to two sharper versions: one click replaces it. */
export const RewriteCard: React.FC<RewriteCardProps> = ({
  tokens,
  suggestion,
  index,
  total,
  skipSuggestions,
  onSkipChange,
  onChoose,
  onKeep,
}) => {
  const [editing, setEditing] = useState<string | null>(null);
  return (
    <CardFrame
      tokens={tokens}
      testId="wizard-rewrite-card"
      title="Can we make this more precise?"
      progress={total > 1 ? `${index + 1} of ${total}` : undefined}
      skipSuggestions={skipSuggestions}
      onSkipChange={onSkipChange}
    >
      <Box>
        <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
          {FIELD_LABELS[suggestion.field] ?? 'Your answer'}: you wrote
        </Typography>
        <Typography
          data-testid="wizard-rewrite-original"
          sx={{ fontSize: '13px', p: 1, border: `1px solid ${tokens.border}`, borderRadius: '3px' }}
        >
          <MarkdownView source={suggestion.original} variant="inline" />
        </Typography>
        {suggestion.why && (
          <Typography data-testid="wizard-rewrite-why" sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
            <MarkdownView source={suggestion.why} variant="inline" />
          </Typography>
        )}
      </Box>
      <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>Did you mean one of these?</Typography>
      {suggestion.rewrites.map((text, i) => (
        <Box key={i} sx={{ display: 'flex', gap: 1, alignItems: 'stretch' }}>
          <Button
            variant="outlined"
            size="small"
            data-testid={`wizard-rewrite-option-${i}`}
            onClick={() => onChoose(text)}
            sx={{ flex: 1, textTransform: 'none', justifyContent: 'flex-start', textAlign: 'left', fontSize: '13px' }}
          >
            {plainText(text)}
          </Button>
          <Button
            size="small"
            data-testid={`wizard-rewrite-edit-${i}`}
            onClick={() => setEditing(text)}
            sx={{ flexShrink: 0 }}
          >
            Edit
          </Button>
        </Box>
      ))}
      {editing !== null && (
        <Box sx={{ display: 'flex', gap: 1 }}>
          <TextField
            size="small"
            fullWidth
            multiline
            value={editing}
            onChange={(e) => setEditing(e.target.value)}
            inputProps={{ 'data-testid': 'wizard-rewrite-text' }}
          />
          <Button
            variant="contained"
            size="small"
            disabled={!editing.trim()}
            data-testid="wizard-rewrite-use"
            onClick={() => onChoose(editing.trim())}
          >
            Use this
          </Button>
        </Box>
      )}
      <Box>
        <Button size="small" data-testid="wizard-rewrite-none" onClick={onKeep}>
          I&apos;ll describe it myself
        </Button>
      </Box>
    </CardFrame>
  );
};

interface EdgeCardProps {
  tokens: FacetTokens;
  question: EdgeQuestion;
  index: number;
  total: number;
  skipSuggestions: boolean;
  onSkipChange: (skip: boolean) => void;
  onChoose: (choice: string) => void;
}

/** One "What should happen when...?" question with 2 or 3 answers to click. */
export const EdgeCaseCard: React.FC<EdgeCardProps> = ({
  tokens,
  question,
  index,
  total,
  skipSuggestions,
  onSkipChange,
  onChoose,
}) => {
  const [text, setText] = useState<string | null>(null);
  return (
    <CardFrame
      tokens={tokens}
      testId="wizard-edge-card"
      title={question.question}
      progress={`Question ${index + 1} of ${total}`}
      skipSuggestions={skipSuggestions}
      onSkipChange={onSkipChange}
    >
      {question.why && (
        <Typography data-testid="wizard-edge-why" sx={{ fontSize: '12px', color: tokens.textMuted }}>
          <MarkdownView source={question.why} variant="inline" />
        </Typography>
      )}
      {question.options.map((option, i) => (
        <Box key={i} sx={{ display: 'flex', gap: 1, alignItems: 'stretch' }}>
          <Button
            variant="outlined"
            size="small"
            data-testid={`wizard-edge-option-${i}`}
            onClick={() => onChoose(option)}
            sx={{ flex: 1, textTransform: 'none', justifyContent: 'flex-start', textAlign: 'left', fontSize: '13px' }}
          >
            {plainText(option)}
          </Button>
          <Button
            size="small"
            data-testid={`wizard-edge-edit-${i}`}
            onClick={() => setText(option)}
            sx={{ flexShrink: 0 }}
          >
            Edit
          </Button>
        </Box>
      ))}
      {text === null ? (
        <Box>
          <Button size="small" data-testid="wizard-edge-none" onClick={() => setText('')}>
            None of these
          </Button>
        </Box>
      ) : (
        <Box sx={{ display: 'flex', gap: 1 }}>
          <TextField
            size="small"
            fullWidth
            autoFocus
            placeholder="Say what should happen"
            value={text}
            onChange={(e) => setText(e.target.value)}
            inputProps={{ 'data-testid': 'wizard-edge-text' }}
          />
          <Button
            variant="contained"
            size="small"
            disabled={!text.trim()}
            data-testid="wizard-edge-use"
            onClick={() => onChoose(text.trim())}
          >
            Use this
          </Button>
        </Box>
      )}
    </CardFrame>
  );
};

/** One check of the card: wording, why, and whether the person checks it themselves. */
export interface CheckRow {
  text: string;
  why: string;
  /** Written by the person (not one of the proposed checks). */
  own: boolean;
  include: boolean;
  self: boolean;
}

interface ChecksCardProps {
  tokens: FacetTokens;
  rows: CheckRow[];
  page: number;
  skipSuggestions: boolean;
  onSkipChange: (skip: boolean) => void;
  onChange: (rows: CheckRow[]) => void;
  /** Go on: the next page of checks, or (on the last page) apply the confirmed ones. */
  onContinue: () => void;
}

/** "How we'll know it works": up to 3 checks per card, each editable, with "Add your own check". */
export const ChecksCard: React.FC<ChecksCardProps> = ({
  tokens,
  rows,
  page,
  skipSuggestions,
  onSkipChange,
  onChange,
  onContinue,
}) => {
  const [editingAt, setEditingAt] = useState<number | null>(null);
  const [draft, setDraft] = useState('');
  const pages = Math.max(1, Math.ceil(rows.length / ITEMS_PER_CARD));
  const last = page >= pages - 1;
  const start = page * ITEMS_PER_CARD;
  const visible = rows.slice(start, start + ITEMS_PER_CARD);
  const included = rows.filter((r) => r.include && r.text.trim()).length;
  const update = (at: number, patch: Partial<CheckRow>) =>
    onChange(rows.map((r, i) => (i === at ? { ...r, ...patch } : r)));
  const add = () => {
    const text = draft.trim();
    if (!text || included >= MAX_CHECKS) return;
    onChange([...rows, { text, why: '', own: true, include: true, self: false }]);
    setDraft('');
  };
  return (
    <CardFrame
      tokens={tokens}
      testId="wizard-checks-card"
      title="How we'll know it works"
      progress={pages > 1 ? `${page + 1} of ${pages}` : undefined}
      skipSuggestions={skipSuggestions}
      onSkipChange={onSkipChange}
    >
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
        Keep the checks you agree with, and change the words if they are not right. PRISM will
        test the finished product against them.
      </Typography>
      {visible.map((row, offset) => {
        const at = start + offset;
        return (
          <Box
            key={at}
            data-testid={`wizard-check-${at}`}
            sx={{ p: 1, border: `1px solid ${tokens.border}`, borderRadius: '3px', display: 'flex', flexDirection: 'column', gap: 0.5 }}
          >
            <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 0.5 }}>
              <Checkbox
                size="small"
                checked={row.include}
                onChange={(e) => update(at, { include: e.target.checked })}
                inputProps={{ 'aria-label': 'Use this check', 'data-testid': `wizard-check-include-${at}` } as React.InputHTMLAttributes<HTMLInputElement>}
                sx={{ p: 0.5 }}
              />
              {editingAt === at ? (
                <TextField
                  size="small"
                  fullWidth
                  multiline
                  autoFocus
                  value={row.text}
                  onChange={(e) => update(at, { text: e.target.value })}
                  onBlur={() => setEditingAt(null)}
                  inputProps={{ 'data-testid': `wizard-check-input-${at}` }}
                />
              ) : (
                <Typography data-testid={`wizard-check-text-${at}`} sx={{ fontSize: '13px', flex: 1, pt: 0.5 }}>
                  <MarkdownView source={row.text} variant="inline" />
                </Typography>
              )}
              <Button
                size="small"
                data-testid={`wizard-check-edit-${at}`}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => setEditingAt(editingAt === at ? null : at)}
                sx={{ flexShrink: 0 }}
              >
                {editingAt === at ? 'Done' : 'Edit'}
              </Button>
            </Box>
            {row.why && (
              <Typography data-testid={`wizard-check-why-${at}`} sx={{ fontSize: '12px', color: tokens.textMuted, pl: 4.5 }}>
                <MarkdownView source={row.why} variant="inline" />
              </Typography>
            )}
            <FormControlLabel
              sx={{ m: 0, pl: 3.5 }}
              control={
                <Checkbox
                  size="small"
                  checked={row.self}
                  disabled={!row.include}
                  onChange={(e) => update(at, { self: e.target.checked })}
                  inputProps={{ 'data-testid': `wizard-check-self-${at}` } as React.InputHTMLAttributes<HTMLInputElement>}
                />
              }
              label={<Typography sx={{ fontSize: '12px' }}>I&apos;ll check this one myself in the final walkthrough</Typography>}
            />
          </Box>
        );
      })}
      {last && (
        <Box sx={{ display: 'flex', gap: 1 }}>
          <TextField
            size="small"
            fullWidth
            placeholder="Add your own check"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') add();
            }}
            inputProps={{ 'data-testid': 'wizard-check-add-input' }}
          />
          <Button
            size="small"
            variant="outlined"
            disabled={!draft.trim() || included >= MAX_CHECKS}
            data-testid="wizard-check-add"
            onClick={add}
          >
            Add
          </Button>
        </Box>
      )}
      <Box sx={{ display: 'flex', gap: 1, justifyContent: 'space-between', alignItems: 'center' }}>
        <Button
          size="small"
          data-testid="wizard-checks-none"
          onClick={() => onChange(rows.map((r) => (r.own ? r : { ...r, include: false, self: false })))}
        >
          None of these
        </Button>
        <Button variant="contained" size="small" data-testid="wizard-checks-confirm" onClick={onContinue}>
          {last
            ? included > 0
              ? `Confirm ${included} check${included === 1 ? '' : 's'}`
              : 'Continue without checks'
            : 'Next checks'}
        </Button>
      </Box>
    </CardFrame>
  );
};
