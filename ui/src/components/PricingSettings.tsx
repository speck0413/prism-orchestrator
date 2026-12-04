import React, { useEffect, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { ModelPrice, PriceRow, PricingConfig, PricingSource, PricingView } from '../types/prism';
import { getPricing, setPriceOverride } from '../api/prismClient';
import { roleLabel } from './settings/rolesModel';
import { InlineError } from './common/InlineError';

const SOURCES: { value: PricingSource; label: string }[] = [
  { value: 'models.dev', label: 'models.dev (public price table)' },
  { value: 'aws', label: 'AWS Bedrock (needs the aws CLI)' },
  { value: 'url', label: 'A URL (models.dev format)' },
  { value: 'file', label: 'Only the project\'s own prices' },
  { value: 'none', label: 'No prices' },
];

/** What stops a price source from being saved, in words (null when it is fine). */
export function pricingProblem(pricing: PricingConfig | null): string | null {
  return pricing?.source === 'url' && !(pricing.url ?? '').trim() ? 'A custom source needs a URL.' : null;
}

/** `$4`, `$0.10`: USD per million tokens. */
export function formatPrice(v: number): string {
  return Number.isInteger(v) ? `$${v}` : `$${v.toFixed(v < 1 ? 3 : 2).replace(/0+$/, '').replace(/\.$/, '')}`;
}

/** When the prices were fetched, in words. */
export function fetchedText(fetchedAt: number | null, nowSecs: number = Math.floor(Date.now() / 1000)): string {
  if (fetchedAt === null) return 'Never fetched';
  const mins = Math.max(0, Math.floor((nowSecs - fetchedAt) / 60));
  if (mins < 1) return 'Fetched just now';
  if (mins < 60) return `Fetched ${mins} minute${mins === 1 ? '' : 's'} ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 48) return `Fetched ${hours} hour${hours === 1 ? '' : 's'} ago`;
  return `Fetched ${Math.floor(hours / 24)} days ago`;
}

function cacheText(p: ModelPrice): string {
  return p.cache_read > 0 || p.cache_write > 0 ? `${formatPrice(p.cache_read)} / ${formatPrice(p.cache_write)}` : '–';
}

/** What a person typed for one model's price: the first problem in words, else the numbers. */
export function parsePriceFields(f: {
  input: string;
  output: string;
  cacheRead: string;
  cacheWrite: string;
}): { error: string } | { price: { input: number; output: number; cache_read?: number; cache_write?: number } } {
  const num = (text: string, name: string, required: boolean): number | undefined | { error: string } => {
    const t = text.trim();
    if (!t) return required ? { error: `${name} price is needed.` } : undefined;
    const n = Number(t);
    return Number.isFinite(n) && n >= 0 ? n : { error: `${name} price must be a number, zero or more.` };
  };
  const input = num(f.input, 'Input', true);
  const output = num(f.output, 'Output', true);
  const cache_read = num(f.cacheRead, 'Cache read', false);
  const cache_write = num(f.cacheWrite, 'Cache write', false);
  for (const v of [input, output, cache_read, cache_write]) {
    if (typeof v === 'object') return v;
  }
  return {
    price: {
      input: input as number,
      output: output as number,
      cache_read: cache_read as number | undefined,
      cache_write: cache_write as number | undefined,
    },
  };
}

interface Editing {
  /** Row key, or `new` for a model not in the table. */
  key: string;
  harness: string;
  model: string;
  hasOverride: boolean;
  input: string;
  output: string;
  cacheRead: string;
  cacheWrite: string;
}

const rowKey = (r: PriceRow) => (r.role ? `role-${r.role}` : `other-${r.model}`);

function startEdit(r: PriceRow): Editing {
  const p = r.price;
  const text = (v: number | undefined) => (v === undefined || v === 0 ? '' : String(v));
  return {
    key: rowKey(r),
    harness: r.harness,
    model: r.model,
    hasOverride: r.origin === 'override',
    input: p ? String(p.input) : '',
    output: p ? String(p.output) : '',
    cacheRead: text(p?.cache_read),
    cacheWrite: text(p?.cache_write),
  };
}

interface Props {
  tokens: FacetTokens;
  /** The source in the page's draft (null = the default, models.dev). */
  pricing: PricingConfig | null;
  onChange: (pricing: PricingConfig) => void;
  /** Changes after each save, so the table is read again. */
  savedTick?: number;
}

/**
 * Settings › Spending › Prices: where model prices come from (a field of the page's draft), when
 * they were fetched, and the prices of the project's roles. "Refresh now" acts at once.
 */
export const PricingSettings: React.FC<Props> = ({ tokens, pricing, onChange, savedTick = 0 }) => {
  const [view, setView] = useState<PricingView | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [editError, setEditError] = useState<string | null>(null);
  const source: PricingSource = pricing?.source ?? 'models.dev';
  const url = pricing?.url ?? '';
  const change = (patch: Partial<PricingConfig>) =>
    onChange({
      source,
      url: pricing?.url ?? null,
      refresh_hours: pricing?.refresh_hours ?? view?.status.refresh_hours ?? 24,
      ...patch,
    });

  useEffect(() => {
    let live = true;
    // The cached table at once, then a refresh when it is due (never blocks the screen).
    getPricing('cache')
      .then((v) => {
        if (live) setView(v);
        return getPricing('stale');
      })
      .then((v) => live && setView(v))
      .catch((e) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [savedTick]);

  const refreshNow = async () => {
    setBusy(true);
    setError(null);
    try {
      setView(await getPricing('force'));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const patchEdit = (patch: Partial<Editing>) => setEditing((e) => (e ? { ...e, ...patch } : e));
  const saveEdit = async (clear: boolean) => {
    if (!editing) return;
    let price: { input: number; output: number; cache_read?: number; cache_write?: number } | null = null;
    if (!clear) {
      if (!editing.model.trim()) {
        setEditError('Enter a model id.');
        return;
      }
      const parsed = parsePriceFields(editing);
      if ('error' in parsed) {
        setEditError(parsed.error);
        return;
      }
      price = parsed.price;
    }
    setBusy(true);
    setEditError(null);
    try {
      setView(await setPriceOverride(editing.harness, editing.model, price));
      setEditing(null);
    } catch (e) {
      setEditError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const beginNew = () => {
    setEditError(null);
    setEditing({
      key: 'new',
      harness: view?.rows[0]?.harness ?? '',
      model: '',
      hasOverride: false,
      input: '',
      output: '',
      cacheRead: '',
      cacheWrite: '',
    });
  };
  const beginEdit = (r: PriceRow) => {
    setEditError(null);
    setEditing(startEdit(r));
  };
  const priceField = (field: 'input' | 'output' | 'cacheRead' | 'cacheWrite', label: string, testId: string) => (
    <TextField
      size="small"
      label={label}
      value={editing?.[field] ?? ''}
      onChange={(e) => patchEdit({ [field]: e.target.value })}
      inputProps={{ 'data-testid': testId, inputMode: 'decimal' }}
      sx={{ width: 150, '& .MuiInputBase-root': { fontSize: '12px' }, '& label': { fontSize: '12px' } }}
    />
  );
  const editor = editing && (
    <Box
      data-testid="pricing-editor"
      sx={{ display: 'flex', flexDirection: 'column', gap: 0.75, p: 1, border: `1px solid ${tokens.border}`, borderRadius: 1 }}
    >
      <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>
        {editing.key === 'new' ? 'Add a price' : `Price for ${editing.model}`} (USD per million tokens)
      </Typography>
      <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        {editing.key === 'new' && (
          <TextField
            size="small"
            label="Model id"
            value={editing.model}
            onChange={(e) => patchEdit({ model: e.target.value })}
            inputProps={{ 'data-testid': 'pricing-edit-model' }}
            sx={{ width: 220, '& .MuiInputBase-root': { fontSize: '12px' }, '& label': { fontSize: '12px' } }}
          />
        )}
        {priceField('input', 'Input', 'pricing-edit-input')}
        {priceField('output', 'Output', 'pricing-edit-output')}
        {priceField('cacheRead', 'Cache read (optional)', 'pricing-edit-cache-read')}
        {priceField('cacheWrite', 'Cache write (optional)', 'pricing-edit-cache-write')}
      </Box>
      {editError && (
        <Typography data-testid="pricing-edit-error" role="alert" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
          {editError}
        </Typography>
      )}
      <Box sx={{ display: 'flex', gap: 1 }}>
        <Button size="small" variant="contained" data-testid="pricing-edit-save" disabled={busy} onClick={() => void saveEdit(false)}>
          Save price
        </Button>
        {editing.hasOverride && (
          <Button size="small" data-testid="pricing-edit-clear" disabled={busy} onClick={() => void saveEdit(true)}>
            Clear
          </Button>
        )}
        <Button size="small" data-testid="pricing-edit-cancel" disabled={busy} onClick={() => setEditing(null)}>
          Cancel
        </Button>
      </Box>
    </Box>
  );
  const editButton = (r: PriceRow) => (
    <Box component="td" sx={cell}>
      <Button
        size="small"
        data-testid={`pricing-edit-${rowKey(r)}`}
        aria-label={`Edit price for ${r.model}`}
        disabled={busy}
        onClick={() => beginEdit(r)}
        sx={{ minWidth: 0, height: 24, fontSize: '12px' }}
      >
        Edit
      </Button>
    </Box>
  );

  const muted = { fontSize: '12px', color: tokens.textMuted };
  const status = view?.status;
  const savedSource = view?.status.source ?? source;
  const online = savedSource === 'models.dev' || savedSource === 'aws' || savedSource === 'url';
  const cell = { fontSize: '12px', py: 0.25, pr: 2 };
  const selectStyle: React.CSSProperties = {
    height: 28,
    fontSize: 12,
    backgroundColor: tokens.contentBg,
    color: tokens.textPrimary,
    border: `1px solid ${tokens.border}`,
    borderRadius: 3,
    padding: '0 6px',
    minWidth: 260,
  };

  return (
    <Box data-testid="settings-pricing" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75, maxWidth: 760 }}>
      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }} title="pricing">
        Model prices for estimates and projections. What you actually spend is always what the agents report.
      </Typography>
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Typography component="label" htmlFor="settings-pricing-source" sx={{ fontSize: '12px', fontWeight: 600 }}>
          Price source
        </Typography>
        <select
          id="settings-pricing-source"
          className="prism-select"
          data-testid="settings-pricing-source"
          value={source}
          onChange={(e) => {
            change({ source: e.target.value as PricingSource });
          }}
          style={selectStyle}
        >
          {SOURCES.map((s) => (
            <option key={s.value} value={s.value}>
              {s.label}
            </option>
          ))}
        </select>
        {source === 'url' && (
          <TextField
            size="small"
            placeholder="https://…/api.json"
            value={url}
            onChange={(e) => change({ url: e.target.value })}
            inputProps={{ 'data-testid': 'settings-pricing-url', 'aria-label': 'Price table URL' }}
            sx={{ width: 280, '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
          />
        )}
        <Button
          size="small"
          data-testid="settings-pricing-refresh"
          disabled={busy || !online}
          onClick={() => void refreshNow()}
          sx={{ height: 28 }}
        >
          Refresh now
        </Button>
      </Box>
      <Typography data-testid="settings-pricing-fetched" sx={{ fontSize: '12px' }}>
        {online ? fetchedText(status?.fetched_at ?? null) : 'No online source: only the project\'s own prices are used'}
        {status && online ? ` · refreshed at most every ${status.refresh_hours} hours` : ''}
        {status && status.models > 0 ? ` · ${status.models} models` : ''}
      </Typography>
      {pricingProblem(pricing) && (
        <Typography data-testid="settings-pricing-field-error" role="alert" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
          {pricingProblem(pricing)}
        </Typography>
      )}
      {status?.note && (
        <Typography data-testid="settings-pricing-note" sx={{ fontSize: '12px', color: 'var(--prism-status-needs-you-fg)' }}>
          {status.note}
        </Typography>
      )}
      {error && (
        <InlineError testId="settings-pricing-error" error={error} doing="saving the prices" />
      )}
      <Box component="table" data-testid="settings-pricing-table" sx={{ borderCollapse: 'collapse', width: '100%' }}>
        <thead>
          <tr style={{ textAlign: 'left', color: tokens.textMuted, fontSize: 12 }}>
            <th>Kind of work</th>
            <th>Model</th>
            <th>Input / M</th>
            <th>Output / M</th>
            <th>Cache read / write</th>
            <th>Priced as</th>
            <th>Manual price</th>
          </tr>
        </thead>
        <tbody>
          {(view?.rows ?? []).map((r) => (
            <tr key={r.role} data-testid={`pricing-row-${r.role}`}>
              <Box component="td" sx={cell} title={r.role}>{roleLabel(r.role)}</Box>
              <Box component="td" sx={{ ...cell, fontWeight: 600 }}>{r.model}</Box>
              {r.price ? (
                <>
                  <Box component="td" sx={cell} data-testid={`pricing-input-${r.role}`}>{formatPrice(r.price.input)}</Box>
                  <Box component="td" sx={cell} data-testid={`pricing-output-${r.role}`}>{formatPrice(r.price.output)}</Box>
                  <Box component="td" sx={cell}>{cacheText(r.price)}</Box>
                  <Box component="td" sx={cell}>
                    {r.origin === 'override' ? 'your override' : r.provider}
                  </Box>
                </>
              ) : (
                <Box component="td" colSpan={4} sx={{ ...cell, color: tokens.textMuted }} data-testid={`pricing-none-${r.role}`}>
                  no price (unknown or local model; use Edit to type one)
                </Box>
              )}
              {editButton(r)}
            </tr>
          ))}
          {(view?.other_overrides ?? []).map((r) => (
            <tr key={rowKey(r)} data-testid={`pricing-row-${rowKey(r)}`}>
              <Box component="td" sx={{ ...cell, color: tokens.textMuted }}>Not used by a role</Box>
              <Box component="td" sx={{ ...cell, fontWeight: 600 }}>{r.model}</Box>
              {r.price && (
                <>
                  <Box component="td" sx={cell}>{formatPrice(r.price.input)}</Box>
                  <Box component="td" sx={cell}>{formatPrice(r.price.output)}</Box>
                  <Box component="td" sx={cell}>{cacheText(r.price)}</Box>
                </>
              )}
              <Box component="td" sx={cell}>your override</Box>
              {editButton(r)}
            </tr>
          ))}
        </tbody>
      </Box>
      {editor || (
        <Box>
          <Button size="small" data-testid="pricing-add" disabled={busy} onClick={beginNew}>
            Add a price for another model
          </Button>
        </Box>
      )}
      <Typography sx={muted}>
        Prices you type here are saved in the project's pricing file (.prism/pricing.toml) and override any source. Without a price the built-in averages are used.
      </Typography>
    </Box>
  );
};
