import React, { useCallback, useEffect, useState } from 'react';
import { Box, Button, TextField, Typography } from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { ModelPrice, PricingConfig, PricingSource, PricingView } from '../types/prism';
import { getPricing, setPricingSource } from '../api/prismClient';

const SOURCES: { value: PricingSource; label: string }[] = [
  { value: 'models.dev', label: 'models.dev (public price table)' },
  { value: 'aws', label: 'AWS Bedrock (needs the aws CLI)' },
  { value: 'url', label: 'A URL (models.dev format)' },
  { value: 'file', label: 'Only .prism/pricing.toml' },
  { value: 'none', label: 'No prices' },
];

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

interface Props {
  tokens: FacetTokens;
  /** Called after the source was saved, so the settings draft stays in step. */
  onSaved?: (pricing: PricingConfig) => void;
}

/** Settings: where model prices come from, when they were fetched, and the project's models' prices. */
export const PricingSettings: React.FC<Props> = ({ tokens, onSaved }) => {
  const [view, setView] = useState<PricingView | null>(null);
  const [source, setSource] = useState<PricingSource>('models.dev');
  const [url, setUrl] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const show = useCallback((next: PricingView) => {
    setView(next);
    setSource(next.status.source);
    setUrl(next.status.url ?? '');
  }, []);

  useEffect(() => {
    let live = true;
    // The cached table at once, then a refresh when it is due (never blocks the screen).
    getPricing('cache')
      .then((v) => {
        if (live) show(v);
        return getPricing('stale');
      })
      .then((v) => live && show(v))
      .catch((e) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [show]);

  const run = async (work: () => Promise<PricingView>, done?: PricingConfig) => {
    setBusy(true);
    setError(null);
    setSaved(false);
    try {
      show(await work());
      if (done) {
        onSaved?.(done);
        setSaved(true);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const muted = { fontSize: '12px', color: tokens.textMuted };
  const status = view?.status;
  const online = source === 'models.dev' || source === 'aws' || source === 'url';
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
        <Typography sx={{ fontSize: '12px', fontWeight: 600 }}>Price source</Typography>
        <select
          className="prism-select"
          data-testid="settings-pricing-source"
          value={source}
          onChange={(e) => {
            setSource(e.target.value as PricingSource);
            setSaved(false);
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
            onChange={(e) => setUrl(e.target.value)}
            inputProps={{ 'data-testid': 'settings-pricing-url', 'aria-label': 'Price table URL' }}
            sx={{ width: 280, '& .MuiInputBase-root': { fontSize: '12px', height: 28 } }}
          />
        )}
        <Button
          size="small"
          variant="contained"
          data-testid="settings-pricing-save"
          disabled={busy || (source === 'url' && url.trim() === '')}
          onClick={() =>
            void run(() => setPricingSource(source, source === 'url' ? url.trim() : null), {
              source,
              url: source === 'url' ? url.trim() : null,
              refresh_hours: status?.refresh_hours ?? 24,
            })
          }
          sx={{ height: 28 }}
        >
          Use this source
        </Button>
        <Button
          size="small"
          data-testid="settings-pricing-refresh"
          disabled={busy || !online}
          onClick={() => void run(() => getPricing('force'))}
          sx={{ height: 28 }}
        >
          Refresh now
        </Button>
      </Box>
      <Typography data-testid="settings-pricing-fetched" sx={{ fontSize: '12px' }}>
        {online ? fetchedText(status?.fetched_at ?? null) : 'No online source: only .prism/pricing.toml is used'}
        {status && online ? ` · refreshed at most every ${status.refresh_hours} hours` : ''}
        {status && status.models > 0 ? ` · ${status.models} models` : ''}
      </Typography>
      {saved && (
        <Typography data-testid="settings-pricing-saved" sx={{ fontSize: '12px', color: 'var(--prism-status-ok-fg)' }}>
          Price source saved.
        </Typography>
      )}
      {status?.note && (
        <Typography data-testid="settings-pricing-note" sx={{ fontSize: '12px', color: 'var(--prism-status-needs-you-fg)' }}>
          {status.note}
        </Typography>
      )}
      {error && (
        <Typography data-testid="settings-pricing-error" sx={{ fontSize: '12px', color: 'var(--prism-status-error-fg)' }}>
          {error}
        </Typography>
      )}
      <Box component="table" data-testid="settings-pricing-table" sx={{ borderCollapse: 'collapse', width: '100%' }}>
        <thead>
          <tr style={{ textAlign: 'left', color: tokens.textMuted, fontSize: 12 }}>
            <th>Role</th>
            <th>Model</th>
            <th>Input / M</th>
            <th>Output / M</th>
            <th>Cache read / write</th>
            <th>Priced as</th>
          </tr>
        </thead>
        <tbody>
          {(view?.rows ?? []).map((r) => (
            <tr key={r.role} data-testid={`pricing-row-${r.role}`}>
              <Box component="td" sx={cell}>{r.role}</Box>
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
                  no price (unknown or local model; add one to .prism/pricing.toml)
                </Box>
              )}
            </tr>
          ))}
        </tbody>
      </Box>
      <Typography sx={muted}>
        Prices in .prism/pricing.toml override any source. Without a price the built-in averages are used.
      </Typography>
    </Box>
  );
};
