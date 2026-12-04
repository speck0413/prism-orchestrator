// Settings › AI tools and models › "AI coding tools on this computer" (design spec C7): one row
// per tool PRISM knows, whether it was found, its version and where, which one this project uses,
// and a way to say where a missing one is.
import React from 'react';
import { Box, Button, InputBase, MenuItem, Select, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import CheckIcon from '@mui/icons-material/Check';
import CloseIcon from '@mui/icons-material/Close';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import { BusyButton } from '../BusyButton';
import { STATUS_VAR } from '../../theme/tokens';
import { harnessWords, toolVersionWords } from '../../utils/words';
import { useModelCatalog } from '../models/useModelCatalog';
import type { Addon, HarnessInfo, PrismConfig } from '../../types/prism';
import { approveAddon, listAddons } from '../../api/prismClient';
import { InlineError } from '../common/InlineError';
import { LoadingState } from '../common/LoadingState';

interface AiToolsCardProps {
  workspaceRoot?: string;
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
}

/** Tools a project can run on that detection does not look for: the "custom" tool is set up by hand. */
const CUSTOM_TOOL = 'custom';

const chip = (tone: 'ok' | 'waiting' | 'neutral' | 'usage') => (t: Theme) => ({
  display: 'inline-flex',
  alignItems: 'center',
  gap: 0.5,
  height: 22,
  px: 0.75,
  fontSize: '12px',
  borderRadius: `${t.prism.radius.pill}px`,
  whiteSpace: 'nowrap' as const,
  color: tone === 'neutral' ? t.prism.text.secondary : STATUS_VAR[tone].fg,
  bgcolor: tone === 'neutral' ? t.prism.surface.sunken : STATUS_VAR[tone].bg,
  border: `1px solid ${tone === 'neutral' ? t.prism.border.hairline : STATUS_VAR[tone].border}`,
});

/** The path the settings give a tool, if any. */
export function configuredPath(config: PrismConfig, tool: string): string {
  const own = config.harnesses?.[tool]?.binary_path?.trim();
  if (own) return own;
  return config.harness.active === tool ? (config.harness.binary_path ?? '').trim() : '';
}

/** Write a tool's path where the runner looks for it (`[harnesses.<tool>]`; `[harness]` for the project's own tool). */
export function withToolPath(config: PrismConfig, tool: string, path: string): PrismConfig {
  const next = structuredClone(config);
  const value = path.trim() || null;
  const harnesses = { ...(next.harnesses ?? {}) };
  if (value) harnesses[tool] = { ...(harnesses[tool] ?? {}), binary_path: value };
  else delete harnesses[tool];
  next.harnesses = harnesses;
  if (next.harness.active === tool) next.harness = { ...next.harness, binary_path: value };
  return next;
}

/** Add-on packs: name, version, signed, on or off, and Approve. Nothing is drawn without a pack. */
const AddonsList: React.FC<{ workspaceRoot?: string }> = ({ workspaceRoot }) => {
  const [addons, setAddons] = React.useState<Addon[]>([]);
  const [busy, setBusy] = React.useState<string | null>(null);
  const [error, setError] = React.useState('');
  React.useEffect(() => {
    let live = true;
    listAddons(workspaceRoot)
      .then((a) => live && setAddons(a))
      .catch(() => live && setAddons([]));
    return () => {
      live = false;
    };
  }, [workspaceRoot]);
  if (addons.length === 0) return null;
  const approve = async (id: string) => {
    setBusy(id);
    setError('');
    try {
      const next = await approveAddon(id, workspaceRoot);
      setAddons((prev) => prev.map((a) => (a.id === id ? next : a)));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };
  return (
    <Box data-testid="addons-list" component="section" aria-labelledby="addons-title" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75, pt: 1 }}>
      <Typography id="addons-title" variant="subtitle1" component="h3">
        Add-ons
      </Typography>
      <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>
        An add-on teaches PRISM a field. It runs only after you approve it, and again after any change to it.
      </Typography>
      {addons.map((a) => (
        <Box key={a.id} data-testid={`addon-${a.id}`} sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <Typography sx={{ fontWeight: 600 }}>{a.id}</Typography>
          <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>{a.version}</Typography>
          <Box component="span" sx={chip(a.signed ? 'ok' : 'neutral')}>
            {a.signed ? 'Signed' : 'Not signed'}
          </Box>
          <Box component="span" data-testid={`addon-state-${a.id}`} sx={chip(a.on ? 'ok' : 'neutral')}>
            {a.on ? 'On' : a.trust === 'approved' ? 'Off (not used here)' : a.trust === 'changed' ? 'Off (changed)' : 'Off (not approved)'}
          </Box>
          {a.trust !== 'approved' && (
            <BusyButton
              size="small"
              variant="contained"
              busy={busy === a.id}
              busyLabel="Approving…"
              data-testid={`addon-approve-${a.id}`}
              onClick={() => void approve(a.id)}
            >
              Approve
            </BusyButton>
          )}
        </Box>
      ))}
      {error && (
        <Typography role="alert" sx={{ fontSize: '13px', color: 'var(--prism-status-error-fg)' }}>
          {error}
        </Typography>
      )}
    </Box>
  );
};

export const AiToolsCard: React.FC<AiToolsCardProps> = ({ workspaceRoot, draft, setDraft }) => {
  const catalog = useModelCatalog(workspaceRoot);
  const [checking, setChecking] = React.useState(false);
  const [editing, setEditing] = React.useState<string | null>(null);
  const [pathText, setPathText] = React.useState('');
  const active = draft.harness.active;

  const tools: HarnessInfo[] = [...catalog.harnesses];
  if (!tools.some((h) => h.name === active)) {
    tools.push({ name: active, display_name: harnessWords(active), found: false, version: null, path: null, experimental: active !== 'claude' });
  }

  const checkAgain = async () => {
    setChecking(true);
    try {
      await catalog.refresh();
    } finally {
      setChecking(false);
    }
  };
  const setActive = (name: string) => setDraft((prev) => ({ ...prev, harness: { ...prev.harness, active: name } }));
  const savePath = (name: string) => {
    setDraft((prev) => withToolPath(prev, name, pathText));
    setEditing(null);
  };

  const activeTool = tools.find((h) => h.name === active);
  const activeMissing = !catalog.loading && activeTool && !activeTool.found;

  return (
    <Box
      data-testid="settings-section-harness"
      sx={(t: Theme) => ({
        p: 2.5,
        bgcolor: t.prism.surface.paper,
        border: `1px solid ${t.prism.border.hairline}`,
        borderRadius: `${t.prism.radius.card}px`,
        display: 'flex',
        flexDirection: 'column',
        gap: 1.5,
      })}
    >
      <Box sx={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: 2, flexWrap: 'wrap' }}>
        <Box>
          <Typography variant="subtitle1" component="h3">
            AI coding tools on this computer
          </Typography>
          <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>
            Only tools that are found can be chosen. Everything except Claude Code is experimental.
          </Typography>
        </Box>
        <BusyButton
          size="small"
          variant="outlined"
          data-testid="ai-tools-check-again"
          busy={checking || catalog.refreshing}
          busyLabel="Checking…"
          startIcon={<RefreshOutlinedIcon sx={{ fontSize: 15 }} />}
          onClick={() => void checkAgain()}
        >
          Check again
        </BusyButton>
      </Box>

      <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, flexWrap: 'wrap' }}>
        <Typography component="label" id="settings-harness-label" htmlFor="settings-harness-select" sx={{ fontSize: '13px', fontWeight: 600 }}>
          This project uses
        </Typography>
        <Select
          size="small"
          id="settings-harness-select"
          labelId="settings-harness-label"
          value={active}
          data-testid="settings-harness-select"
          data-ready={catalog.loading ? 'false' : 'true'}
          disabled={catalog.loading}
          title="harness.active"
          onChange={(e) => setActive(String(e.target.value))}
          renderValue={(v) => harnessWords(String(v))}
          sx={{ minWidth: 200, fontSize: '13px' }}
        >
          {tools.map((h) => (
            <MenuItem
              key={h.name}
              value={h.name}
              disabled={!h.found && h.name !== active}
              data-testid={`settings-harness-option-${h.name}`}
              sx={{ fontSize: '13px' }}
            >
              {harnessWords(h.name)}
              {!h.found && !catalog.loading && ' (not found)'}
            </MenuItem>
          ))}
          <MenuItem value={CUSTOM_TOOL} sx={{ fontSize: '13px' }} data-testid="settings-harness-option-custom">
            {harnessWords(CUSTOM_TOOL)}
          </MenuItem>
        </Select>
      </Box>

      {activeMissing && (
        <Typography
          role="alert"
          data-testid="ai-tools-active-missing"
          sx={(t: Theme) => ({ fontSize: '13px', color: STATUS_VAR.error.fg, p: 1, border: `1px solid ${STATUS_VAR.error.border}`, bgcolor: STATUS_VAR.error.bg, borderRadius: `${t.prism.radius.control}px` })}
        >
          {harnessWords(active)} is not on this computer, so nothing can be built. Choose a tool that was found, or set the path to {harnessWords(active)}.
        </Typography>
      )}

      <Box role="table" aria-label="AI coding tools" sx={{ display: 'flex', flexDirection: 'column' }}>
        <Box
          role="row"
          sx={{ display: 'grid', gridTemplateColumns: 'minmax(120px,1fr) 96px 72px minmax(100px,1.4fr) 128px', gap: 1, py: 0.5, color: 'text.secondary', fontSize: '12px' }}
        >
          {['Tool', 'Status', 'Version', 'Where', ''].map((h, i) => (
            <Box key={i} role="columnheader">
              {h}
            </Box>
          ))}
        </Box>
        {tools.map((h) => {
          const isActive = h.name === active;
          const path = h.path ?? '';
          const typed = configuredPath(draft, h.name);
          return (
            <Box
              key={h.name}
              role="row"
              data-testid={`ai-tool-row-${h.name}`}
              data-found={h.found ? 'true' : 'false'}
              sx={(t: Theme) => ({
                display: 'grid',
                gridTemplateColumns: 'minmax(120px,1fr) 96px 72px minmax(100px,1.4fr) 128px',
                gap: 1,
                alignItems: 'center',
                py: 1,
                borderTop: `1px solid ${t.prism.border.hairline}`,
              })}
            >
              <Box role="cell" sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
                <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>{harnessWords(h.name)}</Typography>
                {h.name !== 'claude' && (
                  <Box component="span" data-testid={`ai-tool-experimental-${h.name}`} sx={chip('usage')}>
                    Experimental
                  </Box>
                )}
              </Box>
              <Box role="cell">
                <Box component="span" data-testid={`ai-tool-status-${h.name}`} sx={chip(h.found ? 'ok' : 'waiting')}>
                  {h.found ? <CheckIcon sx={{ fontSize: 14 }} aria-hidden /> : <CloseIcon sx={{ fontSize: 14 }} aria-hidden />}
                  {h.found ? 'Found' : 'Not found'}
                </Box>
              </Box>
              <Box role="cell" data-testid={`ai-tool-version-${h.name}`} sx={{ fontSize: '13px' }}>
                {h.found ? toolVersionWords(h.version, h) || '–' : ''}
              </Box>
              <Box
                role="cell"
                data-testid={`ai-tool-path-${h.name}`}
                sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px', overflowWrap: 'anywhere', color: h.found ? 'text.primary' : 'text.secondary' })}
              >
                {h.found ? path : typed ? `${typed} (not checked yet: save, then check again)` : <span style={{ fontFamily: 'inherit' }}>Not on this computer</span>}
              </Box>
              <Box role="cell" sx={{ display: 'flex', justifyContent: 'flex-end' }}>
                {isActive ? (
                  <Box component="span" data-testid={`ai-tool-default-${h.name}`} sx={chip('ok')}>
                    Default
                  </Box>
                ) : h.found ? (
                  <Button size="small" variant="outlined" data-testid={`ai-tool-make-default-${h.name}`} onClick={() => setActive(h.name)}>
                    Make default
                  </Button>
                ) : (
                  <Button
                    size="small"
                    variant="outlined"
                    data-testid={`ai-tool-set-path-${h.name}`}
                    aria-expanded={editing === h.name}
                    onClick={() => {
                      setEditing(editing === h.name ? null : h.name);
                      setPathText(typed);
                    }}
                  >
                    Set the path…
                  </Button>
                )}
              </Box>
              {editing === h.name && (
                <Box sx={{ gridColumn: '1 / -1', display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                  <InputBase
                    value={pathText}
                    autoFocus
                    onChange={(e) => setPathText(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') savePath(h.name);
                      if (e.key === 'Escape') setEditing(null);
                    }}
                    placeholder={`Where ${harnessWords(h.name)} is, e.g. /usr/local/bin/${h.name}`}
                    inputProps={{ 'data-testid': `ai-tool-path-input-${h.name}`, 'aria-label': `Path to ${harnessWords(h.name)}`, title: h.name === active ? 'harness.binary_path' : `harnesses.${h.name}.binary_path` }}
                    sx={(t: Theme) => ({ flex: 1, minWidth: 240, px: 1, height: 32, fontFamily: t.prism.font.mono, fontSize: '12px', border: `1px solid ${t.prism.border.strong}`, borderRadius: `${t.prism.radius.control}px` })}
                  />
                  <Button size="small" variant="contained" data-testid={`ai-tool-path-use-${h.name}`} onClick={() => savePath(h.name)}>
                    Use this path
                  </Button>
                  <Button size="small" data-testid={`ai-tool-path-cancel-${h.name}`} onClick={() => setEditing(null)}>
                    Cancel
                  </Button>
                  <Typography sx={{ fontSize: '12px', color: 'text.secondary', flexBasis: '100%' }}>
                    Save the settings, then choose Check again to look for it there.
                  </Typography>
                </Box>
              )}
            </Box>
          );
        })}
        {catalog.error && (
          <InlineError
            testId="ai-tools-error"
            error={catalog.error}
            doing="looking for AI coding tools"
            actions={[{ label: 'Check again', onClick: () => void catalog.refresh(), testId: 'ai-tools-error-retry' }]}
          />
        )}
        {catalog.loading && (
          <LoadingState testId="ai-tools-loading" size="compact" text="Looking for AI coding tools…" />
        )}
      </Box>
      <AddonsList workspaceRoot={workspaceRoot} />
    </Box>
  );
};
