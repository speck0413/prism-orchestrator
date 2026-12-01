import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Box, Typography } from '@mui/material';
import SearchIcon from '@mui/icons-material/Search';
import type { FacetTokens } from '../theme/facetTheme';
import type {
  LaunchMode,
  Ticket,
  ViewTabId,
  WorkspaceSummary,
} from '../types/prism';

interface CommandPaletteProps {
  open: boolean;
  tokens: FacetTokens;
  tickets: Ticket[];
  workspaces: WorkspaceSummary[];
  onClose: () => void;
  onSelectTab: (tab: ViewTabId) => void;
  onSelectTicket: (ticketId: string) => void;
  onOpenHomeHub: () => void;
  onOpenWizard: () => void;
  onOpenSettings: () => void;
  onRefreshModels: () => void;
  onToggleEngineeringDrawer: () => void;
  onSwitchWorkspace: (workspaceRoot: string) => void;
  onToggleTheme: () => void;
  onToggleSidePanel: () => void;
  onChangeLaunchMode: (mode: LaunchMode) => void;
}

interface PaletteItem {
  id: string;
  category: string;
  label: string;
  hint?: string;
  action: () => void;
}

export const CommandPalette: React.FC<CommandPaletteProps> = ({
  open,
  tokens,
  tickets,
  workspaces,
  onClose,
  onSelectTab,
  onSelectTicket,
  onOpenHomeHub,
  onOpenWizard,
  onOpenSettings,
  onRefreshModels,
  onToggleEngineeringDrawer,
  onSwitchWorkspace,
  onToggleTheme,
  onToggleSidePanel,
  onChangeLaunchMode,
}) => {
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    // Reset when the palette closes, not when it opens: a reset on open runs after the first paint
    // and can wipe text typed into the freshly shown input (Enter then ran the unfiltered first item).
    if (open) {
      const t = setTimeout(() => inputRef.current?.focus(), 0);
      return () => clearTimeout(t);
    }
    setQuery('');
    setActiveIndex(0);
    return undefined;
  }, [open]);

  const items = useMemo<PaletteItem[]>(() => {
    const commands: PaletteItem[] = [
      {
        id: 'open-home-hub',
        category: 'Workspace',
        label: 'Open Project Home Hub',
        action: onOpenHomeHub,
      },
      {
        id: 'new-project-wizard',
        category: 'Workspace',
        label: 'New project (Setup Wizard)',
        action: onOpenWizard,
      },
      {
        id: 'open-settings',
        category: 'Settings',
        label: 'Open PRISM Settings (prism.config.toml)',
        action: onOpenSettings,
      },
      {
        id: 'refresh-models',
        category: 'Models',
        label: 'Refresh models (probe harness & endpoints)',
        action: onRefreshModels,
      },
      {
        id: 'toggle-engineering-drawer',
        category: 'Drawer',
        label: 'Toggle Engineering Drawer (Git Diff & Audit)',
        action: onToggleEngineeringDrawer,
      },
      {
        id: 'view-kanban',
        category: 'View',
        label: 'Open Kanban board',
        action: () => onSelectTab('kanban'),
      },
      {
        id: 'view-board',
        category: 'View',
        label: 'Open Agent Chat',
        action: () => onSelectTab('board'),
      },
      {
        id: 'view-gantt',
        category: 'View',
        label: 'Open Gantt dependency timeline',
        action: () => onSelectTab('gantt'),
      },
      {
        id: 'view-matrix',
        category: 'View',
        label: 'Open Vertical Slices Matrix',
        action: () => onSelectTab('matrix'),
      },
      {
        id: 'view-prd',
        category: 'View',
        label: 'Open PRD specification',
        action: () => onSelectTab('prd'),
      },
      {
        id: 'toggle-theme',
        category: 'Appearance',
        label: 'Toggle Light / VS Code Dark+ theme',
        action: onToggleTheme,
      },
      {
        id: 'toggle-sidebar',
        category: 'Layout',
        label: 'Toggle Explorer & Outline side panel',
        hint: 'Ctrl+B',
        action: onToggleSidePanel,
      },
      {
        id: 'launch-stable',
        category: 'Launch',
        label: 'Switch Launch mode to Stable',
        action: () => onChangeLaunchMode('stable'),
      },
      {
        id: 'launch-experimental',
        category: 'Launch',
        label: 'Switch Launch mode to Experimental',
        action: () => onChangeLaunchMode('experimental'),
      },
    ];

    const workspaceItems: PaletteItem[] = workspaces.map((ws) => ({
      id: `workspace-${ws.project_id}`,
      category: 'Switch',
      label: `Switch workspace: ${ws.project_name}`,
      hint: ws.active_phase,
      action: () => onSwitchWorkspace(ws.workspace_root),
    }));

    const ticketItems: PaletteItem[] = tickets.map((t) => ({
      id: `ticket-${t.id}`,
      category: 'Ticket',
      label: `${t.id}: ${t.title}`,
      hint: t.model_assignment.model,
      action: () => onSelectTicket(t.id),
    }));

    const all = [...commands, ...workspaceItems, ...ticketItems];
    const q = query.trim().toLowerCase();
    if (!q) return all;
    return all.filter(
      (item) =>
        item.label.toLowerCase().includes(q) ||
        item.category.toLowerCase().includes(q) ||
        (item.hint?.toLowerCase().includes(q) ?? false),
    );
  }, [
    tickets,
    workspaces,
    query,
    onSelectTab,
    onSelectTicket,
    onOpenHomeHub,
    onOpenWizard,
    onOpenSettings,
    onRefreshModels,
    onToggleEngineeringDrawer,
    onSwitchWorkspace,
    onToggleTheme,
    onToggleSidePanel,
    onChangeLaunchMode,
  ]);

  if (!open) return null;

  const runItem = (item: PaletteItem) => {
    item.action();
    onClose();
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActiveIndex((prev) => (items.length ? (prev + 1) % items.length : 0));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActiveIndex((prev) =>
        items.length ? (prev - 1 + items.length) % items.length : 0,
      );
    } else if (e.key === 'Enter' && items[activeIndex]) {
      e.preventDefault();
      runItem(items[activeIndex]);
    }
  };

  return (
    <Box
      role="dialog"
      aria-modal="true"
      aria-label="Command and search palette"
      data-testid="command-palette-dialog"
      onClick={onClose}
      sx={{
        position: 'fixed',
        inset: 0,
        zIndex: 1300,
        bgcolor: 'rgba(0, 0, 0, 0.35)',
        display: 'flex',
        justifyContent: 'center',
        alignItems: 'flex-start',
        pt: '36px',
      }}
    >
      <Box
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
        sx={{
          width: 480,
          maxWidth: '90vw',
          bgcolor: tokens.panelBg,
          color: tokens.textPrimary,
          border: `1px solid ${tokens.border}`,
          borderRadius: '4px',
          boxShadow: '0 8px 28px rgba(0, 0, 0, 0.4)',
          overflow: 'hidden',
        }}
      >
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 1.5,
            px: 2.5,
            height: 36,
            borderBottom: `1px solid ${tokens.border}`,
            bgcolor: tokens.contentBg,
          }}
        >
          <SearchIcon sx={{ fontSize: 16, color: tokens.textMuted }} />
          <input
            ref={inputRef}
            data-testid="command-palette-input"
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActiveIndex(0);
            }}
            placeholder="Type a command, workspace, or ticket ID (e.g., Home, Settings, Gantt)..."
            style={{
              flex: 1,
              border: 'none',
              outline: 'none',
              background: 'transparent',
              color: tokens.textPrimary,
              fontSize: '13px',
            }}
          />
        </Box>

        <Box sx={{ maxHeight: 320, overflowY: 'auto', py: 1 }}>
          {items.length === 0 ? (
            <Typography sx={{ px: 3, py: 2, fontSize: '12px', color: tokens.textMuted }}>
              No matching commands, workspaces, or tickets.
            </Typography>
          ) : (
            items.map((item, idx) => {
              const active = idx === activeIndex;
              return (
                <Box
                  key={item.id}
                  component="button"
                  type="button"
                  data-testid={`palette-item-${item.id}`}
                  onClick={() => runItem(item)}
                  onMouseEnter={() => setActiveIndex(idx)}
                  sx={{
                    width: '100%',
                    height: 26,
                    px: 2.5,
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    border: 'none',
                    bgcolor: active ? tokens.selectionBg : 'transparent',
                    color: active ? tokens.selectionFg : tokens.textPrimary,
                    cursor: 'pointer',
                    fontSize: '12px',
                    textAlign: 'left',
                  }}
                >
                  <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, minWidth: 0 }}>
                    <Typography
                      sx={{
                        fontSize: '12px',
                        color: active ? tokens.selectionFg : tokens.textMuted,
                        minWidth: 72,
                      }}
                    >
                      {item.category}
                    </Typography>
                    <span
                      style={{
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {item.label}
                    </span>
                  </Box>
                  {item.hint && (
                    <Typography
                      sx={{
                        fontSize: '12px',
                        color: active ? tokens.selectionFg : tokens.textMuted,
                        ml: 2,
                      }}
                    >
                      {item.hint}
                    </Typography>
                  )}
                </Box>
              );
            })
          )}
        </Box>
      </Box>
    </Box>
  );
};
