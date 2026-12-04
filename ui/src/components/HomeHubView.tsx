import React, { useState } from 'react';
import {
  Box,
  Button,
  Chip,
  IconButton,
  LinearProgress,
  ListItemText,
  Menu,
  MenuItem,
  TextField,
  Typography,
} from '@mui/material';
import MoreHorizIcon from '@mui/icons-material/MoreHoriz';
import AddOutlinedIcon from '@mui/icons-material/AddOutlined';
import FolderOpenOutlinedIcon from '@mui/icons-material/FolderOpenOutlined';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import ScheduleOutlinedIcon from '@mui/icons-material/ScheduleOutlined';
import { BusyButton } from './BusyButton';
import type { FacetTokens } from '../theme/facetTheme';
import type { WorkspaceSummary } from '../types/prism';
import { EmptyState } from './common/EmptyState';

interface HomeHubViewProps {
  tokens: FacetTokens;
  workspaces: WorkspaceSummary[];
  onOpenWizard: () => void;
  /** Bring an existing project folder into PRISM (a short wizard that reads the folder first). */
  onOpenImport?: () => void;
  onOpenWorkspace: (workspaceRoot: string) => void;
  /** Open the project and then "Add features" for it. */
  onAddFeatures?: (workspaceRoot: string) => void;
  /** Why "Add features" cannot open now (another addition is being planned). */
  addFeaturesBlocked?: string | null;
  /** Open the folder dialog and act on the folder chosen; without it only the path box shows. */
  onPickFolder?: () => Promise<void>;
  onCloseHome: () => void;
}

function formatLastModified(epochSecs: number): string {
  if (!epochSecs) return 'Just now';
  const diffSecs = Math.max(0, Math.floor(Date.now() / 1000) - epochSecs);
  if (diffSecs < 60) return `${diffSecs}s ago`;
  if (diffSecs < 3600) return `${Math.floor(diffSecs / 60)}m ago`;
  if (diffSecs < 86400) return `${Math.floor(diffSecs / 3600)}h ago`;
  return `${Math.floor(diffSecs / 86400)}d ago`;
}

export const HomeHubView: React.FC<HomeHubViewProps> = ({
  tokens,
  workspaces,
  onOpenWizard,
  onOpenImport,
  onOpenWorkspace,
  onAddFeatures,
  addFeaturesBlocked = null,
  onPickFolder,
  onCloseHome,
}) => {
  const [cardMenu, setCardMenu] = useState<{ el: HTMLElement; root: string; id: string } | null>(null);
  const [folderPath, setFolderPath] = useState('');
  const [picking, setPicking] = useState(false);

  const handleOpenFolderSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = folderPath.trim();
    if (!trimmed) return;
    onOpenWorkspace(trimmed);
    setFolderPath('');
  };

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
      <Box
        sx={{
          maxWidth: 960,
          mx: 'auto',
          display: 'flex',
          flexDirection: 'column',
          gap: 3,
        }}
      >
        {/* Header */}
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: 2,
            pb: 2,
            borderBottom: `1px solid ${tokens.border}`,
          }}
        >
          <Box>
            <Typography sx={{ fontSize: '16px', fontWeight: 700 }}>
              Project Home Hub
            </Typography>
            <Typography sx={{ fontSize: '12px', color: tokens.textMuted, mt: 0.5 }}>
              Create a new vertical-slice project or open existing local workspaces with isolated DAG, state machine, and config state.
            </Typography>
          </Box>
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
            <Button
              variant="contained"
              size="small"
              startIcon={<AddOutlinedIcon sx={{ fontSize: 16 }} />}
              data-testid="home-new-project-btn"
              onClick={onOpenWizard}
            >
              New project
            </Button>
            {onOpenImport && (
              <Button
                variant="outlined"
                size="small"
                startIcon={<FolderOpenOutlinedIcon sx={{ fontSize: 16 }} />}
                data-testid="home-import-project-btn"
                onClick={onOpenImport}
              >
                Import existing project
              </Button>
            )}
            <Button
              variant="outlined"
              size="small"
              onClick={onCloseHome}
              data-testid="home-return-workspace-btn"
            >
              Back to workspace
            </Button>
          </Box>
        </Box>

        {/* Open existing local folder */}
        <Box
          component="form"
          onSubmit={handleOpenFolderSubmit}
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 1.5,
            p: 2,
            bgcolor: tokens.panelBg,
            border: `1px solid ${tokens.border}`,
            borderRadius: '3px',
          }}
        >
          <FolderOpenOutlinedIcon sx={{ fontSize: 18, color: tokens.accent }} />
          <TextField
            size="small"
            fullWidth
            placeholder="Open existing local project folder (e.g. /workspace/my-app)"
            value={folderPath}
            onChange={(e) => setFolderPath(e.target.value)}
            inputProps={{
              'data-testid': 'home-open-folder-input',
              'aria-label': 'Local project folder path',
            }}
          />
          {onPickFolder && (
            <BusyButton
              variant="outlined"
              size="small"
              data-testid="home-choose-folder-btn"
              busy={picking}
              busyLabel="Choosing…"
              onClick={() => {
                setPicking(true);
                void onPickFolder().finally(() => setPicking(false));
              }}
              sx={{ flexShrink: 0 }}
            >
              Choose folder…
            </BusyButton>
          )}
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

        {/* Project Cards */}
        <Box>
          <Typography
            sx={{
              fontSize: '12px',
              fontWeight: 700,
              color: tokens.textMuted,
              mb: 1.5,
              letterSpacing: '0.04em',
            }}
          >
            LOCAL WORKSPACES ({workspaces.length})
          </Typography>

          {workspaces.length === 0 && (
            <EmptyState
              testId="home-projects-empty"
              size="compact"
              icon={<FolderOpenOutlinedIcon fontSize="small" />}
              title="You have no projects yet"
              sentence="Start one and PRISM will help you plan it, or open a folder that already has one."
              primary={{ label: 'New project', onClick: onOpenWizard, testId: 'home-projects-empty-new' }}
            />
          )}
          <Box
            sx={{
              display: 'grid',
              gridTemplateColumns: 'repeat(auto-fill, minmax(380px, 1fr))',
              gap: 2,
            }}
          >
            {workspaces.map((ws) => {
              const progressPct =
                ws.total_tickets > 0
                  ? Math.round((ws.verified_tickets / ws.total_tickets) * 100)
                  : 0;
              return (
                <Box
                  key={ws.workspace_root}
                  data-testid={`home-workspace-card-${ws.project_id}`}
                  sx={{
                    p: 2.5,
                    bgcolor: tokens.cardBg,
                    border: `1px solid ${
                      ws.is_active ? tokens.accent : tokens.border
                    }`,
                    borderRadius: '3px',
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 1.5,
                  }}
                >
                  <Box
                    sx={{
                      display: 'flex',
                      alignItems: 'flex-start',
                      justifyContent: 'space-between',
                      gap: 1,
                    }}
                  >
                    <Box sx={{ minWidth: 0 }}>
                      <Typography
                        sx={{
                          fontSize: '13px',
                          fontWeight: 700,
                          color: tokens.textPrimary,
                        }}
                      >
                        {ws.project_name}
                      </Typography>
                      <Typography
                        sx={{
                          fontSize: '12px',
                          color: tokens.textMuted,
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                          whiteSpace: 'nowrap',
                        }}
                      >
                        {ws.workspace_root}
                      </Typography>
                    </Box>
                    <Chip
                      size="small"
                      label={ws.active_phase}
                      data-testid={`home-workspace-phase-${ws.project_id}`}
                      sx={{
                        height: 20,
                        fontSize: '12px',
                        fontWeight: 600,
                        bgcolor: tokens.chipBg,
                        color: tokens.textPrimary,
                        border: `1px solid ${tokens.border}`,
                      }}
                    />
                  </Box>

                  {/* Ticket Progress */}
                  <Box>
                    <Box
                      sx={{
                        display: 'flex',
                        justifyContent: 'space-between',
                        mb: 0.5,
                      }}
                    >
                      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>
                        Ticket progress
                      </Typography>
                      <Typography
                        data-testid={`home-workspace-progress-${ws.project_id}`}
                        sx={{ fontSize: '12px', fontWeight: 600 }}
                      >
                        {ws.verified_tickets} / {ws.total_tickets} verified ({progressPct}%)
                      </Typography>
                    </Box>
                    <LinearProgress
                      variant="determinate"
                      value={progressPct}
                      sx={{
                        height: 5,
                        borderRadius: '2px',
                        bgcolor: tokens.contentBg,
                        '& .MuiLinearProgress-bar': {
                          bgcolor: progressPct === 100 ? 'var(--prism-status-ok-fg)' : tokens.accent,
                        },
                      }}
                    />
                  </Box>

                  {/* Footer metadata & action */}
                  <Box
                    sx={{
                      display: 'flex',
                      alignItems: 'center',
                      justifyContent: 'space-between',
                      pt: 0.5,
                    }}
                  >
                    <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5 }}>
                      <Typography
                        sx={{
                          fontSize: '12px',
                          color: tokens.textMuted,
                          display: 'inline-flex',
                          alignItems: 'center',
                          gap: 0.5,
                        }}
                      >
                        <ScheduleOutlinedIcon sx={{ fontSize: 13 }} />
                        {formatLastModified(ws.last_modified_epoch_secs)}
                      </Typography>
                      <Chip
                        size="small"
                        label={ws.active_harness}
                        sx={{
                          height: 18,
                          fontSize: '12px',
                          bgcolor: tokens.contentBg,
                          color: tokens.textMuted,
                          border: `1px solid ${tokens.border}`,
                        }}
                      />
                    </Box>

                    <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5 }}>
                    <Button
                      size="small"
                      variant={ws.is_active ? 'outlined' : 'contained'}
                      startIcon={
                        ws.is_active ? (
                          <CheckCircleOutlineIcon sx={{ fontSize: 14 }} />
                        ) : undefined
                      }
                      data-testid={`home-open-workspace-${ws.project_id}`}
                      onClick={() => onOpenWorkspace(ws.workspace_root)}
                    >
                      {ws.is_active ? 'Active' : 'Open workspace'}
                    </Button>
                    {onAddFeatures && (
                      <IconButton
                        size="small"
                        aria-label={`More actions for ${ws.project_name}`}
                        aria-haspopup="menu"
                        data-testid={`home-card-menu-${ws.project_id}`}
                        onClick={(e) =>
                          setCardMenu({ el: e.currentTarget, root: ws.workspace_root, id: ws.project_id })
                        }
                      >
                        <MoreHorizIcon fontSize="small" />
                      </IconButton>
                    )}
                    </Box>
                  </Box>
                </Box>
              );
            })}
          </Box>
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
            const root = cardMenu?.root;
            setCardMenu(null);
            if (root) onOpenWorkspace(root);
          }}
        >
          <ListItemText primary="Open" />
        </MenuItem>
        <MenuItem
          data-testid="home-card-menu-add-features"
          disabled={addFeaturesBlocked !== null}
          title={addFeaturesBlocked ?? undefined}
          onClick={() => {
            const root = cardMenu?.root;
            setCardMenu(null);
            if (root) onAddFeatures?.(root);
          }}
        >
          <ListItemText primary="Add features…" />
        </MenuItem>
      </Menu>
    </Box>
  );
};
