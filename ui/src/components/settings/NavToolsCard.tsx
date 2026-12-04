// Settings › AI tools and models › "Code navigation": the switch for `prism nav` (`[nav]` in
// prism.config.toml), the two programs it likes to have (ripgrep and universal-ctags, each optional,
// each with an install that only runs after you confirm), and the language servers found on this
// computer ("available for exact navigation (later)": reported, not used yet).
import React from 'react';
import {
  Box,
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  FormControlLabel,
  Switch,
  TextField,
  Typography,
} from '@mui/material';
import type { Theme } from '@mui/material/styles';
import CheckIcon from '@mui/icons-material/Check';
import CloseIcon from '@mui/icons-material/Close';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import { BusyButton } from '../BusyButton';
import { STATUS_VAR } from '../../theme/tokens';
import { detectNavTools, installNavTool } from '../../api/prismClient';
import type { NavConfig, NavTool, PrismConfig } from '../../types/prism';
import { InlineError } from '../common/InlineError';
import { SettingsCard } from './SettingsParts';

interface NavToolsCardProps {
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
}

export function navOf(config: PrismConfig): NavConfig {
  return { enabled: config.nav?.enabled !== false, provider: config.nav?.provider ?? '', answer_tokens: config.nav?.answer_tokens ?? null };
}

const chip = (found: boolean) => (t: Theme) => ({
  display: 'inline-flex',
  alignItems: 'center',
  gap: 0.5,
  height: 22,
  px: 0.75,
  fontSize: '12px',
  borderRadius: `${t.prism.radius.pill}px`,
  whiteSpace: 'nowrap' as const,
  color: STATUS_VAR[found ? 'ok' : 'waiting'].fg,
  bgcolor: STATUS_VAR[found ? 'ok' : 'waiting'].bg,
  border: `1px solid ${STATUS_VAR[found ? 'ok' : 'waiting'].border}`,
});

export const NavToolsCard: React.FC<NavToolsCardProps> = ({ draft, setDraft }) => {
  const nav = navOf(draft);
  const [tools, setTools] = React.useState<NavTool[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [error, setError] = React.useState<string | null>(null);
  const [confirming, setConfirming] = React.useState<NavTool | null>(null);
  const [installing, setInstalling] = React.useState<string | null>(null);
  const [installNote, setInstallNote] = React.useState<{ id: string; ok: boolean; text: string } | null>(null);

  const look = React.useCallback(async () => {
    setLoading(true);
    try {
      setTools(await detectNavTools());
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);
  React.useEffect(() => {
    void look();
  }, [look]);

  const write = (patch: Partial<NavConfig>) => setDraft((prev) => ({ ...prev, nav: { ...navOf(prev), ...patch } }));

  const install = async (tool: NavTool) => {
    setConfirming(null);
    setInstalling(tool.id);
    setInstallNote(null);
    try {
      const text = await installNavTool(tool.id);
      setInstallNote({ id: tool.id, ok: true, text });
    } catch (e) {
      setInstallNote({ id: tool.id, ok: false, text: String(e) });
    } finally {
      setInstalling(null);
      await look();
    }
  };

  const baseline = tools.filter((t) => t.kind === 'tool');
  const servers = tools.filter((t) => t.kind === 'language_server');
  const foundServers = servers.filter((t) => t.found);

  return (
    <SettingsCard
      title="Code navigation"
      lead="Agents ask PRISM where things are defined and used before they search or read broadly, so they read less."
      testId="settings-section-nav"
      keyName="[nav]"
    >
      <FormControlLabel
        control={
          <Switch
            checked={nav.enabled !== false}
            onChange={(e) => write({ enabled: e.target.checked })}
            inputProps={{ 'data-testid': 'settings-nav-enabled' } as React.InputHTMLAttributes<HTMLInputElement>}
          />
        }
        label="Agents use code navigation"
      />
      <Box sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 2, flexWrap: 'wrap' }}>
        <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>
          Both programs are optional: PRISM falls back to git grep and its own scanner.
        </Typography>
        <BusyButton
          size="small"
          variant="outlined"
          data-testid="nav-tools-check-again"
          busy={loading}
          busyLabel="Checking…"
          startIcon={<RefreshOutlinedIcon sx={{ fontSize: 15 }} />}
          onClick={() => void look()}
        >
          Check again
        </BusyButton>
      </Box>
      {error && <InlineError testId="nav-tools-error" error={error} doing="looking for the navigation tools" />}
      <Box role="table" aria-label="Navigation tools" sx={{ display: 'flex', flexDirection: 'column' }}>
        {baseline.map((t) => (
          <Box
            key={t.id}
            role="row"
            data-testid={`nav-tool-row-${t.id}`}
            data-found={t.found ? 'true' : 'false'}
            sx={(th: Theme) => ({
              display: 'grid',
              gridTemplateColumns: 'minmax(120px,1fr) 96px minmax(100px,2fr) auto',
              gap: 1,
              alignItems: 'center',
              py: 1,
              borderTop: `1px solid ${th.prism.border.hairline}`,
            })}
          >
            <Typography role="cell" sx={{ fontSize: '13px', fontWeight: 600 }}>
              {t.name}
            </Typography>
            <Box role="cell">
              <Box component="span" data-testid={`nav-tool-status-${t.id}`} sx={chip(t.found)}>
                {t.found ? <CheckIcon sx={{ fontSize: 14 }} aria-hidden /> : <CloseIcon sx={{ fontSize: 14 }} aria-hidden />}
                {t.found ? 'Found' : 'Not found'}
              </Box>
            </Box>
            <Typography role="cell" sx={{ fontSize: '12px', color: 'text.secondary', overflowWrap: 'anywhere' }}>
              {t.found ? [t.version, t.path].filter(Boolean).join(' · ') : t.purpose}
            </Typography>
            <Box role="cell" sx={{ display: 'flex', justifyContent: 'flex-end' }}>
              {!t.found && t.can_install && (
                <BusyButton
                  size="small"
                  variant="outlined"
                  data-testid={`nav-tool-install-${t.id}`}
                  busy={installing === t.id}
                  busyLabel="Installing…"
                  onClick={() => setConfirming(t)}
                >
                  Install…
                </BusyButton>
              )}
            </Box>
            {!t.found && t.install_hint && (
              <Typography
                data-testid={`nav-tool-hint-${t.id}`}
                sx={(th: Theme) => ({ gridColumn: '1 / -1', fontFamily: th.prism.font.mono, fontSize: '12px', color: 'text.secondary' })}
              >
                {t.install_hint}
              </Typography>
            )}
            {installNote?.id === t.id && (
              <Typography
                role={installNote.ok ? 'status' : 'alert'}
                data-testid={`nav-tool-install-result-${t.id}`}
                sx={{ gridColumn: '1 / -1', fontSize: '12px', color: installNote.ok ? 'text.secondary' : STATUS_VAR.error.fg, whiteSpace: 'pre-wrap' }}
              >
                {installNote.ok ? 'Installed. Choose Check again if it is not shown as found.' : installNote.text}
              </Typography>
            )}
          </Box>
        ))}
      </Box>
      <Typography data-testid="nav-language-servers" sx={{ fontSize: '13px', color: 'text.secondary' }}>
        {foundServers.length > 0
          ? `Language servers on this computer, available for exact navigation (later): ${foundServers.map((t) => t.id).join(', ')}. PRISM does not use them yet.`
          : 'No language servers found. They would give exact navigation later; PRISM does not need them.'}
      </Typography>
      <TextField
        size="small"
        label="Navigation provider (optional)"
        placeholder="a command that answers with JSON, see the prompts README"
        value={nav.provider ?? ''}
        onChange={(e) => write({ provider: e.target.value })}
        inputProps={{ 'data-testid': 'settings-nav-provider', title: 'nav.provider' }}
        InputLabelProps={{ sx: { fontSize: '12px' } }}
      />
      <Dialog open={!!confirming} onClose={() => setConfirming(null)} data-testid="nav-install-dialog">
        <DialogTitle sx={{ fontSize: '16px', fontWeight: 600 }}>Install {confirming?.name}?</DialogTitle>
        <DialogContent>
          <Typography sx={{ fontSize: '13px', mb: 1 }}>
            PRISM will run this on your computer with its package manager. It may ask for your permission.
          </Typography>
          <Typography
            data-testid="nav-install-command"
            sx={(th: Theme) => ({ fontFamily: th.prism.font.mono, fontSize: '12px', overflowWrap: 'anywhere' })}
          >
            {confirming?.install_command}
          </Typography>
        </DialogContent>
        <DialogActions>
          <Button data-testid="nav-install-cancel" onClick={() => setConfirming(null)}>
            Cancel
          </Button>
          <Button variant="contained" data-testid="nav-install-confirm" onClick={() => confirming && void install(confirming)}>
            Install
          </Button>
        </DialogActions>
      </Dialog>
    </SettingsCard>
  );
};
