// The spending cap on the review step: a suggested raise when spent + the estimate would pass the cap,
// "keep" when what is left already covers it, or a plain line when no cap is set.
import React from 'react';
import { Box, Button, FormControlLabel, Radio, RadioGroup, TextField, Typography } from '@mui/material';
import type { CapAdvice } from './logic';
import { usd, usdRange } from './logic';

export type CapChoice = { kind: 'keep' } | { kind: 'raise' } | { kind: 'other'; amount: string };

interface CapRaiseProps {
  advice: CapAdvice;
  range: { low: number; high: number } | null;
  choice: CapChoice;
  onChoice: (c: CapChoice) => void;
  onSetCap: () => void;
}

/** The cap to save for a choice, or null when the cap stays as it is. */
export function chosenCap(advice: CapAdvice, choice: CapChoice): number | null {
  if (choice.kind === 'raise' && advice.kind === 'raise') return advice.suggested;
  if (choice.kind === 'other') {
    const n = Number(choice.amount.trim().replace(/^\$/, ''));
    return Number.isFinite(n) && n > 0 ? n : null;
  }
  return null;
}

export const CapRaise: React.FC<CapRaiseProps> = ({ advice, range, choice, onChoice, onSetCap }) => {
  const estimate = range ? ` This work is estimated at ${usdRange(range)}.` : '';
  if (advice.kind === 'none' || advice.kind === 'unlimited') {
    return (
      <Box data-testid="add-cap" sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}>
        <Typography sx={{ fontSize: '14px' }}>
          {advice.kind === 'unlimited' ? 'There is no limit on spending.' : 'No spending cap is set.'}
          {estimate}
        </Typography>
        {advice.kind === 'none' && (
          <Button size="small" data-testid="add-cap-set" onClick={onSetCap} sx={{ textTransform: 'none' }}>
            Set a cap
          </Button>
        )}
      </Box>
    );
  }
  const cap = advice.cap;
  const value = choice.kind === 'other' ? 'other' : choice.kind;
  return (
    <Box data-testid="add-cap" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
      <Typography sx={{ fontSize: '12px', color: 'text.secondary' }} data-testid="add-cap-line">
        Spent so far {usd(Number(advice.spent.toFixed(2)))} of a {usd(cap)} cap.{estimate}
      </Typography>
      <RadioGroup
        value={value}
        onChange={(e) => {
          const v = e.target.value;
          onChoice(v === 'other' ? { kind: 'other', amount: '' } : { kind: v as 'keep' | 'raise' });
        }}
        aria-label="Spending cap"
      >
        {advice.kind === 'raise' && (
          <FormControlLabel
            value="raise"
            control={<Radio size="small" inputProps={{ 'data-testid': 'add-cap-raise' } as React.InputHTMLAttributes<HTMLInputElement>} />}
            label={
              <Box>
                <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
                  Raise the cap from {usd(cap)} to {usd(advice.suggested)} (suggested)
                </Typography>
                <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
                  Covers this work with a little room, so the build is not interrupted.
                </Typography>
              </Box>
            }
          />
        )}
        <FormControlLabel
          value="keep"
          control={<Radio size="small" inputProps={{ 'data-testid': 'add-cap-keep' } as React.InputHTMLAttributes<HTMLInputElement>} />}
          label={
            <Box>
              <Typography sx={{ fontSize: '14px', fontWeight: 600 }}>
                {advice.kind === 'raise' ? `Keep ${usd(cap)}` : `Keep the cap at ${usd(cap)} (enough)`}
              </Typography>
              <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
                {advice.kind === 'raise' ? 'The build will probably stop part-way and ask you.' : 'What is left covers this work.'}
              </Typography>
            </Box>
          }
        />
        <FormControlLabel
          value="other"
          control={<Radio size="small" inputProps={{ 'data-testid': 'add-cap-other' } as React.InputHTMLAttributes<HTMLInputElement>} />}
          label={<Typography sx={{ fontSize: '14px', fontWeight: 600 }}>A different amount</Typography>}
        />
      </RadioGroup>
      {choice.kind === 'other' && (
        <TextField
          size="small"
          label="New cap in dollars"
          value={choice.amount}
          onChange={(e) => onChoice({ kind: 'other', amount: e.target.value })}
          inputProps={{ 'data-testid': 'add-cap-amount', inputMode: 'decimal' }}
          sx={{ maxWidth: 200 }}
        />
      )}
    </Box>
  );
};
