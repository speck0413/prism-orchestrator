// Settings › AI tools and models › "Code navigation": the switch for `prism nav` (`[nav]` in
// prism.config.toml), the two programs it likes to have (ripgrep and universal-ctags: normally
// bundled with PRISM; a build without them can download the pinned build into PRISM's own tools
// folder after you confirm; no system install, no admin rights) with where each one in use comes
// from, and the language servers found on this computer ("available for exact navigation (later)":
// reported, not used yet).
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
import { detectNavTools, downloadNavTool } from '../../api/prismClient';
import type { NavConfig, NavTool, PrismConfig } from '../../types/prism';
import { InlineError } from '../common/InlineError';
import { SettingsCard } from './SettingsParts';

interface NavToolsCardProps {
  draft: PrismConfig;
  setDraft: React.Dispatch<React.SetStateAction<PrismConfig>>;
}

export function navOf(config: PrismConfig): NavConfig {
  return { enabled: config.nav?.enabled !== false, provider: config.nav?.provider ?? '', answer_tokens: config.nav?.answer_tokens ?? null, rg_path: config.nav?.rg_path ?? '', ctags_path: config.nav?.ctags_path ?? '' };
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
  const [downloading, setDownloading] = React.useState<string | null>(null);
  const [downloadNote, setDownloadNote] = React.useState<{ id: string; ok: boolean; text: string } | null>(null);

  const look = React.useCallback(async () => {
    setLoading(true);
    try {
      setTools(await detectNavTools({ rg_path: nav.rg_path, ctags_path: nav.ctags_path }));
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [nav.rg_path, nav.ctags_path]);
  React.useEffect(() => {
    void look();
  }, [look]);

  const write = (patch: Partial<NavConfig>) => setDraft((prev) => ({ ...prev, nav: { ...navOf(prev), ...patch } }));

  const download = async (tool: NavTool) => {
    setConfirming(null);
    setDownloading(tool.id);
    setDownloadNote(null);
    try {
      const text = await downloadNavTool(tool.id);
      setDownloadNote({ id: tool.id, ok: true, text });
    } catch (e) {
      setDownloadNote({ id: tool.id, ok: false, text: String(e).replace(/^Error: /, '') });
    } finally {
      setDownloading(null);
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
        label="Enable the prism nav command"
      />
      <Box sx={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 2, flexWrap: 'wrap' }}>
        <Typography sx={{ fontSize: '13px', color: 'text.secondary' }}>
          Both programs are optional: PRISM falls back to git grep and its own scanner. Installers ship with them; nothing is installed on your computer.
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
              {!t.found && t.can_download && (
                <BusyButton
                  size="small"
                  variant="outlined"
                  data-testid={`nav-tool-download-${t.id}`}
                  busy={downloading === t.id}
                  busyLabel="Downloading…"
                  onClick={() => setConfirming(t)}
                >
                  Download into PRISM's tools folder…
                </BusyButton>
              )}
            </Box>
            {t.found && t.source_label && (
              <Typography
                data-testid={`nav-tool-source-${t.id}`}
                data-source={t.source ?? ''}
                sx={{ gridColumn: '1 / -1', fontSize: '12px', color: 'text.secondary' }}
              >
                {t.source_label.charAt(0).toUpperCase() + t.source_label.slice(1)}
              </Typography>
            )}
            {!t.found && !t.can_download && (
              <Typography data-testid={`nav-tool-hint-${t.id}`} sx={{ gridColumn: '1 / -1', fontSize: '12px', color: 'text.secondary' }}>
                PRISM has no download for this kind of computer. Set the path of your own copy below, or leave it: PRISM uses its fallback.
              </Typography>
            )}
            {downloadNote?.id === t.id && (
              <Typography
                role={downloadNote.ok ? 'status' : 'alert'}
                data-testid={`nav-tool-download-result-${t.id}`}
                sx={{ gridColumn: '1 / -1', fontSize: '12px', color: downloadNote.ok ? 'text.secondary' : STATUS_VAR.error.fg, whiteSpace: 'pre-wrap' }}
              >
                {downloadNote.ok ? 'Downloaded and checked.' : downloadNote.text}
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
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))', gap: 1.5 }}>
        <TextField
          size="small"
          label="Your own ripgrep (optional)"
          placeholder="full path; used after PRISM's own, before PATH"
          value={nav.rg_path ?? ''}
          onChange={(e) => write({ rg_path: e.target.value })}
          inputProps={{ 'data-testid': 'settings-nav-rg-path', title: 'nav.rg_path' }}
          InputLabelProps={{ sx: { fontSize: '12px' } }}
        />
        <TextField
          size="small"
          label="Your own universal-ctags (optional)"
          placeholder="full path; used after PRISM's own, before PATH"
          value={nav.ctags_path ?? ''}
          onChange={(e) => write({ ctags_path: e.target.value })}
          inputProps={{ 'data-testid': 'settings-nav-ctags-path', title: 'nav.ctags_path' }}
          InputLabelProps={{ sx: { fontSize: '12px' } }}
        />
      </Box>
      <TextField
        size="small"
        label="Navigation provider (optional)"
        placeholder="a command that answers with JSON, see the prompts README"
        value={nav.provider ?? ''}
        onChange={(e) => write({ provider: e.target.value })}
        inputProps={{ 'data-testid': 'settings-nav-provider', title: 'nav.provider' }}
        InputLabelProps={{ sx: { fontSize: '12px' } }}
      />
      <Dialog open={!!confirming} onClose={() => setConfirming(null)} data-testid="nav-download-dialog">
        <DialogTitle sx={{ fontSize: '16px', fontWeight: 600 }}>Download {confirming?.name} into PRISM's tools folder?</DialogTitle>
        <DialogContent>
          <Typography sx={{ fontSize: '13px', mb: 1 }}>
            PRISM will download {confirming?.name} {confirming?.download_version} (licence {confirming?.download_license}), check it against the
            checksum PRISM ships with, and unpack it into its own folder. Nothing is installed on your computer and no administrator rights are needed.
          </Typography>
          <Typography
            data-testid="nav-download-url"
            sx={(th: Theme) => ({ fontFamily: th.prism.font.mono, fontSize: '12px', overflowWrap: 'anywhere' })}
          >
            {confirming?.download_url}
          </Typography>
          <Typography
            data-testid="nav-download-folder"
            sx={(th: Theme) => ({ fontFamily: th.prism.font.mono, fontSize: '12px', overflowWrap: 'anywhere', mt: 1 })}
          >
            {confirming?.download_folder}
          </Typography>
        </DialogContent>
        <DialogActions>
          <Button data-testid="nav-download-cancel" onClick={() => setConfirming(null)}>
            Cancel
          </Button>
          <Button variant="contained" data-testid="nav-download-confirm" onClick={() => confirming && void download(confirming)}>
            Download
          </Button>
        </DialogActions>
      </Dialog>
    </SettingsCard>
  );
};
