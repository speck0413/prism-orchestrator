// The compact markdown field for notes (design spec I9): live preview as you type, grows with the text, a mini
// toolbar on focus, Ctrl+Enter sends. CodeMirror loads on demand; until it has, a plain textarea with the same
// test id shows and is replaced in place (the text and the caret carry over), so the first keystroke is never lost.
import React, { lazy, Suspense, useRef } from 'react';
import { Box, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';

const FieldEditor = lazy(() => import('../editor/MarkdownFieldEditor'));

export interface MarkdownFieldProps {
  value: string;
  onChange: (value: string) => void;
  /** Ctrl+Enter (or Cmd+Enter): the form's primary action. */
  onSubmit?: () => void;
  placeholder?: string;
  /** Sits on the typing surface (the textarea, then the editor's text), so tests type into it either way. */
  testId: string;
  label?: string;
  ariaLabel?: string;
  helperText?: string;
  /** Test id of the helper or error line (default: the field's test id and `-helper`). */
  helperTestId?: string;
  error?: boolean;
  disabled?: boolean;
  autoFocus?: boolean;
  /** Lines shown when empty (3) and the most it grows to before it scrolls (12). */
  minLines?: number;
  maxLines?: number;
}

export const MarkdownField: React.FC<MarkdownFieldProps> = ({
  value,
  onChange,
  onSubmit,
  placeholder,
  testId,
  label,
  ariaLabel,
  helperText,
  helperTestId,
  error = false,
  disabled = false,
  autoFocus = false,
  minLines = 3,
  maxLines = 12,
}) => {
  const handoff = useRef<{ caret: number; focus: boolean } | null>(null);
  const helpId = `${testId}-help`;
  const fallback = (
    <Box
      component="textarea"
      data-testid={testId}
      aria-label={ariaLabel ?? label ?? placeholder ?? 'Note'}
      aria-describedby={helperText ? helpId : undefined}
      value={value}
      placeholder={placeholder}
      disabled={disabled}
      autoFocus={autoFocus}
      rows={minLines}
      onChange={(e: React.ChangeEvent<HTMLTextAreaElement>) => {
        handoff.current = { caret: e.target.selectionStart, focus: true };
        onChange(e.target.value);
      }}
      onSelect={(e: React.SyntheticEvent<HTMLTextAreaElement>) => {
        handoff.current = { caret: e.currentTarget.selectionStart, focus: document.activeElement === e.currentTarget };
      }}
      onKeyDown={(e: React.KeyboardEvent) => {
        if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && onSubmit) {
          e.preventDefault();
          onSubmit();
        }
      }}
      sx={(t: Theme) => ({
        width: '100%',
        boxSizing: 'border-box',
        resize: 'none',
        p: 2,
        // The textarea is as tall as the editor will be, plus the toolbar row the editor reserves.
        mb: '29px',
        fontFamily: t.prism.font.family,
        fontSize: '13px',
        lineHeight: '20px',
        color: t.prism.text.primary,
        backgroundColor: t.prism.surface.paper,
        border: `1px solid ${error ? t.prism.status.error.border : t.prism.border.strong}`,
        borderRadius: `${t.prism.radius.control}px`,
        '&:focus': { outline: `2px solid ${t.prism.accent.fg}`, outlineOffset: '-1px' },
      })}
    />
  );
  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0, width: '100%' }}>
      {label && (
        <Typography component="label" sx={{ fontSize: '12px', color: 'text.secondary' }} id={`${testId}-label`}>
          {label}
        </Typography>
      )}
      <Suspense fallback={fallback}>
        <FieldEditor
          value={value}
          onChange={onChange}
          onSubmit={onSubmit}
          placeholder={placeholder}
          testId={testId}
          ariaLabel={ariaLabel ?? label}
          disabled={disabled}
          autoFocus={autoFocus}
          minLines={minLines}
          maxLines={maxLines}
          error={error}
          handoff={handoff.current}
        />
      </Suspense>
      {helperText && (
        <Typography
          id={helpId}
          role={error ? 'alert' : undefined}
          data-testid={helperTestId ?? `${testId}-helper`}
          sx={(t: Theme) => ({ fontSize: '12px', color: error ? t.prism.status.error.fg : t.palette.text.secondary })}
        >
          {helperText}
        </Typography>
      )}
    </Box>
  );
};

/** Put the caret in a field by its test id (the editor once it has loaded, the textarea before). */
export function focusField(testId: string): void {
  const reg = (window as unknown as { __prismFields?: Record<string, { focus: () => void }> }).__prismFields;
  if (reg?.[testId]) reg[testId].focus();
  else document.querySelector<HTMLElement>(`[data-testid="${testId}"]`)?.focus();
}
