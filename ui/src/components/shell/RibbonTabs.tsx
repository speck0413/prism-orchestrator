import React, { useState } from 'react';
import { Badge, Box, Button, Divider, IconButton, ListItemText, Menu, MenuItem, Tab, Tabs, Tooltip } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import ExpandLessIcon from '@mui/icons-material/ExpandLess';
import SearchIcon from '@mui/icons-material/Search';
import NotificationsNoneOutlinedIcon from '@mui/icons-material/NotificationsNoneOutlined';
import CheckIcon from '@mui/icons-material/Check';
import TrackChangesOutlinedIcon from '@mui/icons-material/TrackChangesOutlined';
import { RIBBON_TABS, type Command, type RibbonTabId } from './commands';
import type { WorkspaceSummary } from '../../types/prism';

interface RibbonTabsProps {
  commands: Command[];
  tab: RibbonTabId;
  ticketId: string | null;
  hasFile: boolean;
  hasFormat: boolean;
  /** A document editor has keyboard focus: Ctrl+K is Link there, so the search box says Ctrl P. */
  editorFocused?: boolean;
  collapsed: boolean;
  projectName: string;
  recentProjects: WorkspaceSummary[];
  activeRoot: string | null;
  onSelectTab: (tab: RibbonTabId) => void;
  onSwitchProject: (root: string) => void;
  onOpenProjects: () => void;
  onNewProject: () => void;
  /** The scope button next to the project switcher; shown only when the project has scopes. */
  scopeSwitcher?: { label: string } | null;
  onOpenScopes?: (anchor: HTMLElement) => void;
}

const iconBtnSx = (t: Theme) => ({
  width: 30,
  height: 28,
  alignSelf: 'center',
  color: t.prism.text.secondary,
  borderRadius: `${t.prism.radius.control}px`,
  flex: 'none',
  '&:hover': { backgroundColor: t.prism.action.hover, color: t.prism.text.primary },
});

/** The tab row: app mark, project switcher, tabs, search box, bell, theme and collapse. */
export const RibbonTabs: React.FC<RibbonTabsProps> = ({
  commands,
  tab,
  ticketId,
  hasFile,
  hasFormat,
  editorFocused = false,
  collapsed,
  projectName,
  recentProjects,
  activeRoot,
  onSelectTab,
  onSwitchProject,
  onOpenProjects,
  onNewProject,
  scopeSwitcher = null,
  onOpenScopes,
}) => {
  const [projectAnchor, setProjectAnchor] = useState<HTMLElement | null>(null);
  const byId = (id: string) => commands.find((c) => c.id === id);
  const palette = byId('open-palette');
  const needs = byId('needs-you');
  const theme = byId('toggle-theme');
  const collapse = byId('toggle-ribbon');
  const visibleTabs = RIBBON_TABS.filter(
    (t) => !t.contextual || (t.id === 'ticket' && ticketId) || (t.id === 'file' && hasFile) || (t.id === 'format' && hasFormat),
  );
  // A contextual tab that went away must not stay selected.
  const value = visibleTabs.some((t) => t.id === tab) ? tab : 'home';

  const closeProject = () => setProjectAnchor(null);

  return (
    <Box
      data-testid="ribbon-tab-row"
      sx={(t) => ({
        height: 40,
        flex: 'none',
        display: 'flex',
        alignItems: 'stretch',
        gap: 2,
        pl: 3,
        pr: 2,
        bgcolor: t.prism.surface.paper,
        color: t.prism.text.primary,
        borderBottom: collapsed ? `1px solid ${t.prism.border.hairline}` : 'none',
      })}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 2, minWidth: 0, flex: '0 1 auto' }}>
        <Box
          aria-hidden="true"
          sx={(t) => ({
            width: 22,
            height: 22,
            borderRadius: '6px',
            flex: 'none',
            display: 'grid',
            placeItems: 'center',
            fontSize: '12px',
            fontWeight: 700,
            color: t.prism.primary.contrastText,
            background: `conic-gradient(from 210deg, ${t.prism.status.running.solid}, ${t.prism.status.usage.solid}, ${t.prism.status.error.solid}, ${t.prism.status.needsYou.solid}, ${t.prism.status.ok.solid}, ${t.prism.status.running.solid})`,
          })}
        >
          P
        </Box>
        <Button
          data-testid="project-switcher"
          aria-haspopup="menu"
          aria-expanded={Boolean(projectAnchor)}
          aria-label={`Project ${projectName}. Switch project`}
          onClick={(e) => setProjectAnchor(e.currentTarget)}
          endIcon={<ExpandMoreIcon sx={{ fontSize: 16 }} />}
          sx={(t) => ({
            height: 28,
            minWidth: 0,
            maxWidth: 190,
            flexShrink: 1,
            px: 2,
            color: t.prism.text.primary,
            fontSize: '13px',
            fontWeight: 600,
            '& .MuiButton-endIcon': { ml: 0.5 },
            '&:hover': { backgroundColor: t.prism.action.hover },
          })}
        >
          <span
            data-testid="project-switcher-name"
            style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
          >
            {projectName}
          </span>
        </Button>
        {scopeSwitcher && (
          <Button
            data-testid="scope-switcher"
            aria-haspopup="dialog"
            aria-label={`${scopeSwitcher.label}. Choose a scope`}
            onClick={(e) => onOpenScopes?.(e.currentTarget)}
            startIcon={<TrackChangesOutlinedIcon sx={{ fontSize: 16 }} />}
            endIcon={<ExpandMoreIcon sx={{ fontSize: 16 }} />}
            sx={(t) => ({
              height: 28,
              minWidth: 0,
              maxWidth: 240,
              flexShrink: 1,
              px: 2,
              color: t.prism.text.primary,
              fontSize: '13px',
              border: `1px solid ${t.prism.border.hairline}`,
              '& .MuiButton-endIcon, & .MuiButton-startIcon': { ml: 0.5, mr: 0.5 },
              '&:hover': { backgroundColor: t.prism.action.hover },
            })}
          >
            <span data-testid="scope-switcher-name" style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              {scopeSwitcher.label}
            </span>
          </Button>
        )}
        <Menu anchorEl={projectAnchor} open={Boolean(projectAnchor)} onClose={closeProject}>
          {recentProjects.slice(0, 8).map((p) => (
            <MenuItem
              key={p.workspace_root}
              data-testid={`project-switch-${p.project_id}`}
              selected={p.workspace_root === activeRoot}
              onClick={() => {
                closeProject();
                onSwitchProject(p.workspace_root);
              }}
            >
              <ListItemText
                primary={p.project_name}
                secondary={p.workspace_root}
                secondaryTypographyProps={{ fontSize: '12px', noWrap: true, maxWidth: 280 }}
              />
              {p.workspace_root === activeRoot && <CheckIcon sx={{ fontSize: 16, ml: 2 }} />}
            </MenuItem>
          ))}
          {recentProjects.length > 0 && <Divider />}
          <MenuItem
            data-testid="project-switch-all"
            onClick={() => {
              closeProject();
              onOpenProjects();
            }}
          >
            All projects
          </MenuItem>
          <MenuItem
            data-testid="project-switch-new"
            onClick={() => {
              closeProject();
              onNewProject();
            }}
          >
            New project…
          </MenuItem>
        </Menu>
      </Box>

      <Tabs
        value={value}
        aria-label="Ribbon"
        variant="scrollable"
        scrollButtons={false}
        TabIndicatorProps={{ style: { display: 'none' } }}
        sx={{ alignSelf: 'flex-end', minHeight: 36, flex: 'none', ml: 2, '& .MuiTabs-flexContainer': { gap: '2px' } }}
      >
        {visibleTabs.map((t) => {
          const contextual = Boolean(t.contextual);
          const label =
            t.id === 'ticket' && ticketId ? `Ticket · ${ticketId}` : t.id === 'file' ? 'File' : t.id === 'format' ? 'Format' : t.label;
          const selected = value === t.id;
          return (
            <Tab
              key={t.id}
              value={t.id}
              label={label}
              id={`ribbon-tab-${t.id}`}
              data-tab={t.id}
              data-testid={t.id === 'settings' ? 'activity-settings-btn' : `ribbon-tab-${t.id}`}
              aria-label={
                t.id === 'ticket' && ticketId ? `Ticket ${ticketId} tab, contextual` : t.id === 'file' ? 'File tab, contextual' : t.id === 'format' ? 'Format tab, contextual' : undefined
              }
              onClick={() => onSelectTab(t.id)}
              onDoubleClick={() => collapse?.run()}
              sx={(th) => ({
                minHeight: 34,
                height: 34,
                px: 3,
                minWidth: 0,
                borderRadius: '6px 6px 0 0',
                fontSize: '13px',
                fontWeight: selected ? 600 : 400,
                color: contextual ? th.prism.status.usage.fg : selected ? th.prism.text.primary : th.prism.text.secondary,
                backgroundColor: selected
                  ? th.prism.surface.app
                  : contextual
                    ? th.prism.status.usage.bg
                    : 'transparent',
                ml: contextual ? 2 : 0,
                position: 'relative',
                '&.Mui-selected': { color: contextual ? th.prism.status.usage.fg : th.prism.text.primary },
                '&:hover': { backgroundColor: selected ? th.prism.surface.app : th.prism.action.hover, color: th.prism.text.primary },
                '&::after': selected
                  ? {
                      content: '""',
                      position: 'absolute',
                      left: 10,
                      right: 10,
                      bottom: 4,
                      height: 2,
                      borderRadius: '2px',
                      backgroundColor: contextual ? th.prism.status.usage.solid : th.prism.accent.fg,
                    }
                  : {},
              })}
            />
          );
        })}
      </Tabs>

      <Box sx={{ flex: 1, minWidth: 0 }} />

      {palette && (
        <Box
          component="button"
          type="button"
          data-testid="command-palette-trigger"
          aria-keyshortcuts={editorFocused ? 'Control+P' : 'Control+K'}
          onClick={palette.run}
          sx={(t) => ({
            alignSelf: 'center',
            height: 28,
            minWidth: 30,
            width: 300,
            flexShrink: 1,
            display: 'flex',
            alignItems: 'center',
            gap: 2,
            px: 2.5,
            cursor: 'pointer',
            border: `1px solid ${t.prism.border.hairline}`,
            borderRadius: `${t.prism.radius.card}px`,
            backgroundColor: t.prism.surface.sunken,
            color: t.prism.text.secondary,
            fontFamily: 'inherit',
            fontSize: '12px',
            whiteSpace: 'nowrap',
            overflow: 'hidden',
            '&:hover': { backgroundColor: t.prism.action.hover, color: t.prism.text.primary },
          })}
        >
          <SearchIcon sx={{ fontSize: 16, flex: 'none' }} />
          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', minWidth: 0 }}>Search commands and tickets</span>
          <Box
            component="kbd"
            sx={(t) => ({
              ml: 'auto',
              flex: 'none',
              fontFamily: t.prism.font.mono,
              fontSize: '12px',
              border: `1px solid ${t.prism.border.strong}`,
              borderRadius: '4px',
              px: 1,
            })}
          >
            {editorFocused ? 'Ctrl P' : 'Ctrl K'}
          </Box>
        </Box>
      )}

      {needs && (
        <Tooltip title={needs.badge ? `${needs.badge} waiting for you` : 'Nothing is waiting for you'}>
          <span style={{ display: 'inline-flex', alignSelf: 'center' }}>
            <IconButton
              data-testid="ribbon-bell"
              aria-label={needs.badge ? `Requests that need you: ${needs.badge}` : 'Requests that need you'}
              disabled={!needs.enabled}
              onClick={needs.run}
              sx={iconBtnSx}
            >
              <Badge
                badgeContent={needs.badge || undefined}
                max={99}
                slotProps={{ badge: { 'aria-hidden': true } }}
                sx={(t) => ({
                  '& .MuiBadge-badge': {
                    backgroundColor: t.prism.status.needsYou.solid,
                    color: t.prism.status.needsYou.onSolid,
                    fontSize: '12px',
                    fontWeight: 700,
                    minWidth: 18,
                    height: 18,
                  },
                })}
              >
                <NotificationsNoneOutlinedIcon sx={{ fontSize: 18 }} />
              </Badge>
            </IconButton>
          </span>
        </Tooltip>
      )}
      {theme && (
        <Tooltip title="Switch between light and dark">
          <IconButton
            data-testid={theme.testid}
            data-cmd={theme.id}
            aria-label="Switch theme"
            onClick={theme.run}
            sx={iconBtnSx}
          >
            <theme.icon sx={{ fontSize: 18 }} />
          </IconButton>
        </Tooltip>
      )}
      {collapse && (
        <Tooltip title="Collapse the ribbon (Ctrl+F1)">
          <IconButton
            data-testid="ribbon-collapse"
            aria-label={collapsed ? 'Show the ribbon' : 'Collapse the ribbon'}
            aria-expanded={!collapsed}
            onClick={collapse.run}
            sx={iconBtnSx}
          >
            {collapsed ? <ExpandMoreIcon sx={{ fontSize: 18 }} /> : <ExpandLessIcon sx={{ fontSize: 18 }} />}
          </IconButton>
        </Tooltip>
      )}
    </Box>
  );
};
