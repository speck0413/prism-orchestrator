import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Box, Typography } from '@mui/material';
import SearchIcon from '@mui/icons-material/Search';
import type { FacetTokens } from '../theme/facetTheme';
import type { Ticket, WorkspaceSummary } from '../types/prism';
import { paletteEntries, type Command } from './shell/commands';
import { EmptyState } from './common/EmptyState';
import SearchOffOutlinedIcon from '@mui/icons-material/SearchOffOutlined';

interface CommandPaletteProps {
  open: boolean;
  tokens: FacetTokens;
  /** The registry the ribbon is drawn from: the palette lists the same commands. */
  commands: Command[];
  tickets: Ticket[];
  workspaces: WorkspaceSummary[];
  onClose: () => void;
  onSelectTicket: (ticketId: string) => void;
  onSwitchWorkspace: (workspaceRoot: string) => void;
}

interface PaletteItem {
  id: string;
  category: string;
  label: string;
  hint?: string;
  /** Extra words the search also matches (never the "why it is disabled" hint). */
  searchText?: string;
  enabled: boolean;
  action: () => void;
}

export const CommandPalette: React.FC<CommandPaletteProps> = ({
  open,
  tokens,
  commands,
  tickets,
  workspaces,
  onClose,
  onSelectTicket,
  onSwitchWorkspace,
}) => {
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    // Reset when the palette closes, not when it opens: a reset on open runs after the first paint
    // and can wipe text typed into the freshly shown input (Enter then ran the unfiltered first item).
    if (open) return undefined;
    setQuery('');
    setActiveIndex(0);
    return undefined;
  }, [open]);

  // The input takes the focus in the same commit that shows the palette, so no key can land elsewhere first.
  useLayoutEffect(() => {
    if (open) inputRef.current?.focus();
  }, [open]);

  // An open palette owns Escape wherever the focus still is (an editor, the ribbon), before anything else sees it.
  useEffect(() => {
    if (!open) return undefined;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [open, onClose]);

  const items = useMemo<PaletteItem[]>(() => {
    const commandItems: PaletteItem[] = paletteEntries(commands).map((e) => ({
      id: e.id,
      category: e.category,
      label: e.label,
      hint: e.enabled ? e.hint : (e.disabledReason ?? e.hint),
      searchText: e.hint,
      enabled: e.enabled,
      action: e.run,
    }));

    const workspaceItems: PaletteItem[] = workspaces.map((ws) => ({
      id: `workspace-${ws.project_id}`,
      category: 'Switch',
      label: `Switch project: ${ws.project_name}`,
      hint: ws.active_phase,
      enabled: true,
      action: () => onSwitchWorkspace(ws.workspace_root),
    }));

    const ticketItems: PaletteItem[] = tickets.map((t) => ({
      id: `ticket-${t.id}`,
      category: 'Ticket',
      label: `${t.id}: ${t.title}`,
      hint: t.model_assignment.model,
      enabled: true,
      action: () => onSelectTicket(t.id),
    }));

    const all = [...commandItems, ...workspaceItems, ...ticketItems];
    const q = query.trim().toLowerCase();
    if (!q) return all;
    const inLabel = (item: PaletteItem) => item.label.toLowerCase().includes(q);
    const matches = all.filter(
      (item) =>
        inLabel(item) ||
        item.category.toLowerCase().includes(q) ||
        ((item.searchText ?? item.hint)?.toLowerCase().includes(q) ?? false),
    );
    // What is named in the label comes first; the rest keep their order.
    return [...matches.filter(inLabel), ...matches.filter((item) => !inLabel(item))];
  }, [commands, tickets, workspaces, query, onSelectTicket, onSwitchWorkspace]);

  if (!open) return null;

  const runItem = (item: PaletteItem) => {
    if (!item.enabled) return;
    onClose();
    item.action();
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
            placeholder="Type a command, project or ticket (for example New project, Timeline, T07)"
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
            <EmptyState
              testId="palette-empty"
              size="compact"
              icon={<SearchOffOutlinedIcon fontSize="small" />}
              title="Nothing matches that"
              sentence="No commands, projects or tickets match what you typed. Try fewer or different words."
            />
          ) : (
            items.map((item, idx) => {
              const active = idx === activeIndex;
              return (
                <Box
                  key={item.id}
                  component="button"
                  type="button"
                  data-testid={`palette-item-${item.id}`}
                  aria-disabled={!item.enabled || undefined}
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
                    color: !item.enabled ? tokens.textMuted : active ? tokens.selectionFg : tokens.textPrimary,
                    cursor: item.enabled ? 'pointer' : 'default',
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
