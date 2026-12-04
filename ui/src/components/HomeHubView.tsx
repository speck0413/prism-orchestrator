import React, { useState } from 'react';
import {
  Box,
  Button,
  Chip,
  IconButton,
  LinearProgress,
  ListItemIcon,
  ListItemText,
  Menu,
  MenuItem,
  TextField,
  Typography,
} from '@mui/material';
import MoreHorizIcon from '@mui/icons-material/MoreHoriz';
import AddOutlinedIcon from '@mui/icons-material/AddOutlined';
import FolderOpenOutlinedIcon from '@mui/icons-material/FolderOpenOutlined';
import FolderOutlinedIcon from '@mui/icons-material/FolderOutlined';
import OpenInNewOutlinedIcon from '@mui/icons-material/OpenInNewOutlined';
import PlaylistAddOutlinedIcon from '@mui/icons-material/PlaylistAddOutlined';
import PlaylistRemoveOutlinedIcon from '@mui/icons-material/PlaylistRemoveOutlined';
import GitHubIcon from '@mui/icons-material/GitHub';
import ScheduleOutlinedIcon from '@mui/icons-material/ScheduleOutlined';
import { BusyButton } from './BusyButton';
import type { FacetTokens } from '../theme/facetTheme';
import { STATUS_VAR, type StatusName } from '../theme/tokens';
import type { ProjectCard } from '../types/prism';
import { EmptyState } from './common/EmptyState';
import { InlineError } from './common/InlineError';
import { LoadingState } from './common/LoadingState';
import { formatRelativeTime } from '../utils/words';

/** What the run header says about the project that is open: its word and colour. */
export interface LiveProjectStatus {
  root: string;
  word: string;
  tone: StatusName;
}

interface HomeHubViewProps {
  tokens: FacetTokens;
  /** The cards; null while they are being read. */
  projects: ProjectCard[] | null;
  /** The project that is open, with the run header's word for it. */
  liveStatus?: LiveProjectStatus | null;
  onOpenWizard: () => void;
  /** Bring an existing project folder into PRISM (a short wizard that reads the folder first). */
  onOpenImport?: () => void;
  /** Start from a GitHub repository. */
  onOpenGithub?: () => void;
  onOpenWorkspace: (workspaceRoot: string) => void;
  /** Open the project and then "Add features" for it. */
  onAddFeatures?: (workspaceRoot: string) => void;
  /** Why "Add features" cannot open now (another addition is being planned). */
  addFeaturesBlocked?: string | null;
  /** Open the folder dialog and act on the folder chosen; without it only the path box shows. */
  onPickFolder?: () => Promise<void>;
  /** Take a project off the list (the folder is not touched). */
  onForget: (path: string) => Promise<void>;
  /** Pick the folder a moved project is in now, take the old entry off the list and open the new one. */
  onRelocate?: (path: string, name: string) => Promise<void>;
  /** Show the project's folder in the system file manager. */
  onShowInFolder?: (path: string) => Promise<void>;
  onCloseHome: () => void;
}

/** A word for what a project is doing, from what its plan says (the open project uses the run header's word instead). */
function phaseWord(card: ProjectCard): { word: string; tone: StatusName } {
  const s = card.summary;
  if (!s) return { word: card.exists ? 'Cannot be read' : 'Folder not found', tone: 'error' };
  if (s.total_tickets === 0) return { word: 'No plan yet', tone: 'waiting' };
  if (s.verified_tickets === s.total_tickets) return { word: 'Finished', tone: 'ok' };
  if (s.active_phase === 'QA & Verification') return { word: 'Final checks', tone: 'running' };
  if (s.active_phase === 'Implementation') return { word: 'Building', tone: 'running' };
  if (s.verified_tickets > 0) return { word: 'Paused', tone: 'waiting' };
  return { word: 'Not started', tone: 'waiting' };
}

/** A test id and key for a card: the project's id, or the folder's name when there is no readable plan. */
function cardKey(card: ProjectCard): string {
  const raw = card.summary?.project_id ?? card.path.split(/[\\/]/).filter(Boolean).pop() ?? 'project';
  return raw.toLowerCase().replace(/[^a-z0-9-]+/g, '-');
}

export const HomeHubView: React.FC<HomeHubViewProps> = ({
  tokens,
  projects,
  liveStatus = null,
  onOpenWizard,
  onOpenImport,
  onOpenGithub,
  onOpenWorkspace,
  onAddFeatures,
  addFeaturesBlocked = null,
  onPickFolder,
  onForget,
  onRelocate,
  onShowInFolder,
  onCloseHome,
}) => {
  const [cardMenu, setCardMenu] = useState<{ el: HTMLElement; card: ProjectCard } | null>(null);
  const [folderPath, setFolderPath] = useState('');
  const [typing, setTyping] = useState(false);
  const [picking, setPicking] = useState(false);
  const [forgetting, setForgetting] = useState<string | null>(null);
  const [relocating, setRelocating] = useState<string | null>(null);
  /** A card action that failed, shown beside the card. */
  const [cardFailure, setCardFailure] = useState<{ path: string; text: string } | null>(null);

  const handleOpenFolderSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = folderPath.trim();
    if (!trimmed) return;
    onOpenWorkspace(trimmed);
    setFolderPath('');
  };

  const forget = async (card: ProjectCard) => {
    setForgetting(card.path);
    setCardFailure(null);
    try {
      await onForget(card.path);
    } catch (err) {
      setCardFailure({ path: card.path, text: err instanceof Error ? err.message : String(err) });
    } finally {
      setForgetting(null);
    }
  };

  const relocate = async (card: ProjectCard) => {
    if (!onRelocate) return;
    setRelocating(card.path);
    setCardFailure(null);
    try {
      await onRelocate(card.path, card.name);
    } catch (err) {
      setCardFailure({ path: card.path, text: err instanceof Error ? err.message : String(err) });
    } finally {
      setRelocating(null);
    }
  };

  const pathBox = (
    <Box
      component="form"
      onSubmit={handleOpenFolderSubmit}
      data-testid="home-path-form"
      sx={{
        display: 'flex',
        alignItems: 'center',
        gap: 1.5,
        p: 2,
        bgcolor: tokens.panelBg,
        border: `1px solid ${tokens.border}`,
        borderRadius: 1.5,
      }}
    >
      <FolderOpenOutlinedIcon sx={{ fontSize: 18, color: tokens.accent }} />
      <TextField
        size="small"
        fullWidth
        placeholder="Type the path of a project folder"
        value={folderPath}
        onChange={(e) => setFolderPath(e.target.value)}
        inputProps={{
          'data-testid': 'home-open-folder-input',
          'aria-label': 'Local project folder path',
        }}
      />
      <Button
        type="submit"
        variant="outlined"
        size="small"
        data-testid="home-open-folder-btn"
        disabled={!folderPath.trim()}
        sx={{ flexShrink: 0 }}
      >
        Open folder
      </Button>
    </Box>
  );

  return (
    <Box
      data-testid="home-hub-view"
      sx={{
        height: '100%',
        overflowY: 'auto',
        p: 4,
        bgcolor: tokens.contentBg,
        color: tokens.textPrimary,
      }}
    >
      <Box sx={{ maxWidth: 960, mx: 'auto', display: 'flex', flexDirection: 'column', gap: 3 }}>
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            flexWrap: 'wrap',
            gap: 1.5,
            pb: 2,
            borderBottom: `1px solid ${tokens.border}`,
          }}
        >
          <Typography component="h2" data-testid="home-title" sx={{ fontSize: '18px', fontWeight: 600, mr: 'auto' }}>
            Your projects
          </Typography>
          {onPickFolder && (
            <BusyButton
              variant="outlined"
              size="small"
              data-testid="home-choose-folder-btn"
              startIcon={<FolderOpenOutlinedIcon sx={{ fontSize: 16 }} />}
              busy={picking}
              busyLabel="Choosing…"
              onClick={() => {
                setPicking(true);
                void onPickFolder().finally(() => setPicking(false));
              }}
            >
              Open a folder…
            </BusyButton>
          )}
          {onOpenGithub && (
            <Button
              variant="outlined"
              size="small"
              startIcon={<GitHubIcon sx={{ fontSize: 16 }} />}
              data-testid="home-github-btn"
              onClick={onOpenGithub}
            >
              From GitHub…
            </Button>
          )}
          {onOpenImport && (
            <Button
              variant="outlined"
              size="small"
              startIcon={<FolderOutlinedIcon sx={{ fontSize: 16 }} />}
              data-testid="home-import-project-btn"
              onClick={onOpenImport}
            >
              Bring in a folder…
            </Button>
          )}
          <Button
            variant="contained"
            size="small"
            startIcon={<AddOutlinedIcon sx={{ fontSize: 16 }} />}
            data-testid="home-new-project-btn"
            onClick={onOpenWizard}
          >
            New project
          </Button>
          <Button variant="text" size="small" onClick={onCloseHome} data-testid="home-return-workspace-btn">
            Back to the project
          </Button>
        </Box>

        {/* Type a path: the only way to open a folder without a dialog, tucked away when a dialog exists. */}
        {onPickFolder ? (
          <Box>
            <Button size="small" data-testid="home-type-path-toggle" aria-expanded={typing} onClick={() => setTyping((v) => !v)} sx={{ px: 0.5 }}>
              {typing ? 'Hide the path box' : 'Type a path instead'}
            </Button>
            {typing && <Box sx={{ mt: 1 }}>{pathBox}</Box>}
          </Box>
        ) : (
          pathBox
        )}

        <Box>
          {projects === null && (
            <LoadingState testId="home-projects-loading" variant="skeleton" rows={2} size="compact" text="Reading your projects…" />
          )}
          {projects !== null && projects.length === 0 && (
            <EmptyState
              testId="home-projects-empty"
              size="compact"
              icon={<FolderOpenOutlinedIcon fontSize="small" />}
              title="You have no projects yet"
              sentence="Start one and PRISM will help you plan it, or open a folder that already has one."
              primary={{ label: 'New project', onClick: onOpenWizard, testId: 'home-projects-empty-new' }}
            />
          )}
          {projects !== null && projects.length > 0 && (
            <Box
              data-testid="home-project-grid"
              sx={{
                display: 'grid',
                gridTemplateColumns: 'repeat(auto-fill, minmax(280px, 1fr))',
                gap: 3,
              }}
            >
              {projects.map((card) => {
                const key = cardKey(card);
                const s = card.summary;
                const isOpenNow = Boolean(s?.is_active);
                const live = liveStatus && liveStatus.root === card.path ? liveStatus : null;
                const status = live ? { word: live.word, tone: live.tone } : phaseWord(card);
                const colors = STATUS_VAR[status.tone];
                const pct = s && s.total_tickets > 0 ? Math.round((s.verified_tickets / s.total_tickets) * 100) : 0;
                const failure = cardFailure && cardFailure.path === card.path ? cardFailure.text : null;
                if (!card.exists) {
                  return (
                    <Box key={card.path} data-testid={`home-workspace-card-${key}`} data-missing="true" sx={{ gridColumn: '1 / -1' }}>
                      <InlineError
                        testId={`home-project-error-${key}`}
                        words={{
                          kind: 'not_found',
                          sentence: `PRISM could not open ${card.name}`,
                          suggestion: 'The folder was moved or deleted. Choose where it is now, or remove it from this list.',
                          details: `${card.path}: the folder was not found`,
                        }}
                        actions={[
                          ...(onRelocate
                            ? [{ label: 'Choose where it is now…', testId: `home-project-relocate-${key}`, onClick: () => void relocate(card) }]
                            : []),
                          { label: 'Remove from this list', testId: `home-project-remove-${key}`, onClick: () => void forget(card) },
                        ]}
                      />
                      {(forgetting === card.path || relocating === card.path) && (
                        <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>Working…</Typography>
                      )}
                      {failure && (
                        <Typography data-testid={`home-project-failure-${key}`} role="alert" sx={{ fontSize: '12px', color: STATUS_VAR.error.fg, mt: 0.5 }}>
                          {failure}
                        </Typography>
                      )}
                    </Box>
                  );
                }
                return (
                  <Box
                    key={card.path}
                    data-testid={`home-workspace-card-${key}`}
                    data-open={isOpenNow ? 'true' : undefined}
                    sx={{
                      p: 4,
                      bgcolor: tokens.cardBg,
                      border: `1px solid ${isOpenNow ? tokens.accent : tokens.border}`,
                      borderRadius: 1.5,
                      display: 'flex',
                      flexDirection: 'column',
                      gap: 1.5,
                      minWidth: 0,
                    }}
                  >
                    <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
                      <Typography component="h3" data-testid={`home-workspace-name-${key}`} noWrap sx={{ fontSize: '14px', fontWeight: 600, minWidth: 0 }}>
                        {card.name}
                      </Typography>
                      <Chip
                        size="small"
                        label={status.word}
                        data-testid={`home-workspace-phase-${key}`}
                        data-tone={status.tone}
                        sx={{
                          ml: 'auto',
                          height: 22,
                          fontSize: '12px',
                          fontWeight: 600,
                          bgcolor: colors.bg,
                          color: colors.fg,
                          border: `1px solid ${colors.border}`,
                        }}
                      />
                      <IconButton
                        size="small"
                        aria-label={`More for ${card.name}`}
                        aria-haspopup="menu"
                        data-testid={`home-card-menu-${key}`}
                        onClick={(e) => setCardMenu({ el: e.currentTarget, card })}
                      >
                        <MoreHorizIcon fontSize="small" />
                      </IconButton>
                    </Box>
                    <Typography
                      title={card.path}
                      data-testid={`home-workspace-path-${key}`}
                      sx={{ fontSize: '12px', color: tokens.textMuted, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
                    >
                      {card.path}
                    </Typography>

                    {s ? (
                      <Box>
                        <Typography data-testid={`home-workspace-progress-${key}`} sx={{ fontSize: '12px', color: tokens.textMuted, mb: 0.5 }}>
                          {s.verified_tickets} of {s.total_tickets} tickets done
                        </Typography>
                        <LinearProgress
                          variant="determinate"
                          value={pct}
                          aria-label={`${s.verified_tickets} of ${s.total_tickets} tickets done`}
                          sx={{
                            height: 6,
                            borderRadius: 1,
                            bgcolor: tokens.chipBg,
                            '& .MuiLinearProgress-bar': { bgcolor: colors.solid },
                          }}
                        />
                      </Box>
                    ) : (
                      <InlineError
                        testId={`home-project-error-${key}`}
                        words={{
                          kind: 'workspace_damaged',
                          sentence: `PRISM could not read the plan of ${card.name}`,
                          suggestion: 'Open it to see what is wrong, or take it off this list.',
                          details: card.problem ?? '',
                        }}
                        actions={[{ label: 'Remove from this list', testId: `home-project-remove-${key}`, onClick: () => void forget(card) }]}
                      />
                    )}

                    <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, mt: 'auto', pt: 0.5 }}>
                      {s && (
                        <Typography sx={{ fontSize: '12px', color: tokens.textMuted, display: 'inline-flex', alignItems: 'center', gap: 0.5 }}>
                          <ScheduleOutlinedIcon sx={{ fontSize: 14 }} />
                          {formatRelativeTime(s.last_modified_epoch_secs)}
                        </Typography>
                      )}
                      <Button
                        size="small"
                        variant={isOpenNow ? 'outlined' : 'contained'}
                        sx={{ ml: 'auto' }}
                        data-testid={`home-open-workspace-${key}`}
                        onClick={() => onOpenWorkspace(card.path)}
                      >
                        {isOpenNow ? 'Open now' : 'Open'}
                      </Button>
                    </Box>
                    {failure && (
                      <Typography data-testid={`home-project-failure-${key}`} role="alert" sx={{ fontSize: '12px', color: STATUS_VAR.error.fg }}>
                        {failure}
                      </Typography>
                    )}
                  </Box>
                );
              })}
            </Box>
          )}
        </Box>
      </Box>
      <Menu
        anchorEl={cardMenu?.el ?? null}
        open={cardMenu !== null}
        onClose={() => setCardMenu(null)}
        slotProps={{ list: { 'aria-label': 'Project actions' } }}
      >
        <MenuItem
          data-testid="home-card-menu-open"
          onClick={() => {
            const card = cardMenu?.card;
            setCardMenu(null);
            if (card) onOpenWorkspace(card.path);
          }}
        >
          <ListItemIcon><OpenInNewOutlinedIcon fontSize="small" /></ListItemIcon>
          <ListItemText primary="Open" />
        </MenuItem>
        {onAddFeatures && (
          <MenuItem
            data-testid="home-card-menu-add-features"
            disabled={addFeaturesBlocked !== null}
            title={addFeaturesBlocked ?? undefined}
            onClick={() => {
              const card = cardMenu?.card;
              setCardMenu(null);
              if (card) onAddFeatures(card.path);
            }}
          >
            <ListItemIcon><PlaylistAddOutlinedIcon fontSize="small" /></ListItemIcon>
            <ListItemText primary="Add features…" />
          </MenuItem>
        )}
        {onShowInFolder && (
          <MenuItem
            data-testid="home-card-menu-show-folder"
            onClick={() => {
              const card = cardMenu?.card;
              setCardMenu(null);
              if (card) {
                void onShowInFolder(card.path).catch((err) =>
                  setCardFailure({ path: card.path, text: err instanceof Error ? err.message : String(err) }),
                );
              }
            }}
          >
            <ListItemIcon><FolderOpenOutlinedIcon fontSize="small" /></ListItemIcon>
            <ListItemText primary="Show in File Explorer" />
          </MenuItem>
        )}
        <MenuItem
          data-testid="home-card-menu-remove"
          onClick={() => {
            const card = cardMenu?.card;
            setCardMenu(null);
            if (card) void forget(card);
          }}
        >
          <ListItemIcon><PlaylistRemoveOutlinedIcon fontSize="small" /></ListItemIcon>
          <ListItemText primary="Remove from this list" secondary="The folder is not touched" />
        </MenuItem>
      </Menu>
    </Box>
  );
};
