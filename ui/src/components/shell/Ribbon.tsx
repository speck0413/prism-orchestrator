import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Box, ListItemIcon, ListItemText, Menu, MenuItem, Tooltip, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import MoreHorizIcon from '@mui/icons-material/MoreHoriz';
import CheckIcon from '@mui/icons-material/Check';
import {
  commandsForTab,
  type Command,
  type MenuEntry,
  type PlacedCommand,
  type RibbonTabId,
} from './commands';
import { runDocOp } from '../../editor/activeEditor';
import { RibbonTabs } from './RibbonTabs';
import type { WorkspaceSummary } from '../../types/prism';

interface RibbonProps {
  commands: Command[];
  tab: RibbonTabId;
  ticketId: string | null;
  hasFile: boolean;
  /** A document is open in Source or Live preview, so the Format tab shows. */
  hasFormat: boolean;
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

/** Responsive levels of design spec B5: 0 labelled, 1 low commands icon-only, 2 only key commands
 *  labelled, 3 group labels dropped. Past level 3 commands move to the "…" menu one at a time. */
interface Fit {
  key: string;
  level: 0 | 1 | 2 | 3;
  spill: number;
}

const CMD_HEIGHT = 30;

function tooltipFor(c: Command, label: string): string {
  const parts = [label + (c.shortcut ? ` (${c.shortcut})` : '')];
  if (c.help) parts.push(c.help);
  if (!c.enabled && c.disabledReason) parts.push(c.disabledReason);
  return parts.join('. ');
}

/** Spill order: the lowest priority first, and from the right-hand end of the tab. */
function spillOrder(placed: PlacedCommand[]): PlacedCommand[] {
  const spillable = placed.filter((p) => p.place.priority === 'low' || p.place.priority === 'normal');
  return [
    ...spillable.filter((p) => p.place.priority === 'low').reverse(),
    ...spillable.filter((p) => p.place.priority === 'normal').reverse(),
  ];
}

export const Ribbon: React.FC<RibbonProps> = ({
  commands,
  tab,
  ticketId,
  hasFile,
  hasFormat,
  collapsed,
  onSelectTab,
  ...projectProps
}) => {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const rowRef = useRef<HTMLDivElement | null>(null);
  const [width, setWidth] = useState(0);
  // Text widths change when the fonts finish loading: measure again then.
  const [fontsTick, setFontsTick] = useState(0);
  const [fit, setFit] = useState<Fit>({ key: '', level: 0, spill: 0 });
  const [peek, setPeek] = useState(false);
  const [rovingId, setRovingId] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ anchor: HTMLElement; items: MenuEntry[]; cmdId: string } | null>(null);
  const [overflowAnchor, setOverflowAnchor] = useState<HTMLElement | null>(null);

  const placed = useMemo(() => commandsForTab(commands, tab), [commands, tab]);
  const inRow = placed.filter((p) => p.place.priority !== 'overflow');
  const overflowBase = placed.filter((p) => p.place.priority === 'overflow');
  const sig = `${width}|${fontsTick}|${tab}|${collapsed}|${peek}|${inRow.map((p) => `${p.label}${p.command.badge ?? ''}`).join(',')}`;

  const showRow = !collapsed || peek;
  // Below 820 px the group labels always go (spec B5, level 3).
  const minLevel: Fit['level'] = width > 0 && width < 820 ? 3 : 0;

  useEffect(() => {
    const el = rootRef.current;
    if (!el) return undefined;
    setWidth(el.clientWidth);
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    let live = true;
    void document.fonts?.ready.then(() => live && setFontsTick((n) => n + 1));
    return () => {
      live = false;
    };
  }, []);

  // A collapsed ribbon shows its row only while a tab was just chosen, until a command is.
  useEffect(() => {
    if (!collapsed) setPeek(false);
  }, [collapsed]);
  useEffect(() => {
    if (!peek) return undefined;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (rootRef.current?.contains(target)) return;
      // Menus render in a portal: a click there is still part of choosing a command.
      if ((target as HTMLElement).closest?.('[role="menu"], [role="presentation"]')) return;
      setPeek(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setPeek(false);
    };
    document.addEventListener('pointerdown', onDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [peek]);

  // Measure and tighten: reset when anything that changes the width of the row changes, then add
  // one step at a time (before paint) until the row fits.
  useLayoutEffect(() => {
    if (!showRow) return;
    const el = rowRef.current;
    if (!el) return;
    if (fit.key !== sig) {
      setFit({ key: sig, level: minLevel, spill: 0 });
      return;
    }
    if (el.scrollWidth > el.clientWidth + 1) {
      if (fit.level < 3) setFit({ ...fit, level: (fit.level + 1) as Fit['level'] });
      else if (fit.spill < spillOrder(inRow).length) setFit({ ...fit, spill: fit.spill + 1 });
    }
  });

  const spilled = useMemo(
    () => new Set(spillOrder(inRow).slice(0, fit.key === sig ? fit.spill : 0).map((p) => p.command.id)),
    [inRow, fit, sig],
  );
  const level = fit.key === sig ? fit.level : minLevel;

  const rowItems = inRow.filter((p) => !spilled.has(p.command.id));
  // Groups in the order they first appear; a command joins its group wherever it is registered.
  const groupMap = new Map<string, PlacedCommand[]>();
  for (const p of rowItems) groupMap.set(p.place.group, [...(groupMap.get(p.place.group) ?? []), p]);
  const groups = [...groupMap].map(([name, items]) => ({ name, items }));
  const overflowItems: PlacedCommand[] = [...overflowBase, ...inRow.filter((p) => spilled.has(p.command.id))];

  const roving = rowItems.some((p) => p.command.id === rovingId) ? rovingId : (rowItems[0]?.command.id ?? null);

  const afterRun = useCallback(() => {
    if (collapsed) setPeek(false);
    // A closing menu hands the focus back to its button; on these tabs the caret belongs in the text.
    if (tab === 'file' || tab === 'format') window.setTimeout(() => runDocOp('focus'), 0);
  }, [collapsed, tab]);

  const runCommand = (c: Command, el: HTMLElement) => {
    if (c.kind === 'menu' && c.children) {
      setMenu({ anchor: el, items: c.children, cmdId: c.id });
      return;
    }
    c.run();
    afterRun();
  };

  const onToolbarKey = (e: React.KeyboardEvent) => {
    const keys = ['ArrowRight', 'ArrowLeft', 'Home', 'End'];
    if (!keys.includes(e.key)) return;
    const row = rowRef.current;
    if (!row) return;
    const items = Array.from(row.querySelectorAll<HTMLElement>('[data-roving]'));
    const idx = items.indexOf(document.activeElement as HTMLElement);
    if (idx < 0) return;
    e.preventDefault();
    let next = idx;
    if (e.key === 'ArrowRight') next = (idx + 1) % items.length;
    else if (e.key === 'ArrowLeft') next = (idx - 1 + items.length) % items.length;
    else if (e.key === 'Home') next = 0;
    else next = items.length - 1;
    items[next]?.focus();
  };

  const selectTab = (t: RibbonTabId) => {
    onSelectTab(t);
    if (collapsed) setPeek(true);
  };

  const rowHeight = level >= 3 ? 42 : 60;
  const toolbarLabel = tab === 'ticket' ? 'Ticket commands' : `${tab.charAt(0).toUpperCase()}${tab.slice(1)} commands`;

  const renderCommand = (p: PlacedCommand) => {
    const c = p.command;
    const hideLabel = c.iconOnly === true || (level >= 1 && p.place.priority === 'low') || (level >= 2 && p.place.priority !== 'keep');
    const isMenu = c.kind === 'menu';
    const pressed = c.pressed === true;
    const Icon = c.icon;
    return (
      <Tooltip key={c.id} title={tooltipFor(c, p.label)}>
        <Box
          component="button"
          type="button"
          data-cmd={c.id}
          data-cmd-kind={c.kind}
          data-palette-self={c.paletteSelf ? 'true' : undefined}
          data-cmd-children={isMenu ? (c.children ?? []).filter((m) => m.palette !== false).map((m) => m.id).join(' ') : undefined}
          data-testid={c.testid}
          data-roving
          data-primary={c.primary ? 'true' : undefined}
          data-icon-only={hideLabel ? 'true' : undefined}
          aria-label={c.badge && !hideLabel ? undefined : c.badge ? `${p.label} ${c.badge}` : p.label}
          aria-disabled={!c.enabled || undefined}
          aria-pressed={c.kind === 'toggle' ? pressed : undefined}
          aria-haspopup={isMenu ? 'menu' : undefined}
          aria-expanded={isMenu ? menu?.cmdId === c.id : undefined}
          tabIndex={roving === c.id ? 0 : -1}
          onFocus={() => setRovingId(c.id)}
          // On the File and Format tabs a click leaves the caret where it was, so the marks stay revealed.
          onMouseDown={(e: React.MouseEvent) => {
            if (tab === 'file' || tab === 'format') e.preventDefault();
          }}
          onClick={(e: React.MouseEvent<HTMLElement>) => {
            if (!c.enabled) return;
            runCommand(c, e.currentTarget);
          }}
          sx={(t: Theme) => ({
            height: CMD_HEIGHT,
            display: 'inline-flex',
            alignItems: 'center',
            gap: 1.5,
            px: 2,
            flex: 'none',
            fontFamily: 'inherit',
            fontSize: '13px',
            whiteSpace: 'nowrap',
            cursor: c.enabled ? 'pointer' : 'default',
            border: `1px solid ${pressed ? t.prism.status.running.border : 'transparent'}`,
            borderRadius: `${t.prism.radius.control}px`,
            backgroundColor: c.primary ? t.prism.primary.main : pressed ? t.prism.action.selected : 'transparent',
            color: c.primary
              ? t.prism.primary.contrastText
              : c.enabled
                ? t.prism.text.primary
                : t.prism.text.disabled,
            '&:hover': {
              backgroundColor: c.primary ? t.prism.primary.hover : c.enabled ? t.prism.action.hover : 'transparent',
            },
          })}
        >
          <Icon sx={{ fontSize: 16, flex: 'none' }} />
          {!hideLabel && <span>{p.label}</span>}
          {c.badge ? (
            <Box
              component="span"
              data-testid={`${c.id}-badge`}
              sx={(t: Theme) => ({
                display: 'inline-grid',
                placeItems: 'center',
                minWidth: 18,
                height: 18,
                px: 1.25,
                borderRadius: `${t.prism.radius.pill}px`,
                backgroundColor: t.prism.status.needsYou.solid,
                color: t.prism.status.needsYou.onSolid,
                fontSize: '12px',
                fontWeight: 700,
                lineHeight: 1,
              })}
            >
              {c.badge}
            </Box>
          ) : null}
          {isMenu && <ExpandMoreIcon sx={{ fontSize: 14, ml: -0.5, opacity: 0.7 }} />}
        </Box>
      </Tooltip>
    );
  };

  const overflowEntries: { key: string; cmd: Command; label: string; entry?: MenuEntry }[] = [];
  for (const p of overflowItems) {
    if (p.command.kind === 'menu' && p.command.children) {
      for (const child of p.command.children) {
        overflowEntries.push({ key: `${p.command.id}:${child.id}`, cmd: p.command, label: `${p.label}: ${child.label}`, entry: child });
      }
    } else {
      overflowEntries.push({ key: p.command.id, cmd: p.command, label: p.label });
    }
  }

  const commandRow = (
    <Box
      ref={rowRef}
      role="toolbar"
      aria-label={toolbarLabel}
      data-testid="ribbon-command-row"
      data-level={level}
      data-spilled={spilled.size}
      onKeyDown={onToolbarKey}
      sx={(t: Theme) => ({
        height: rowHeight,
        display: 'flex',
        alignItems: 'stretch',
        flex: 'none',
        overflow: 'hidden',
        px: 3,
        pt: level >= 3 ? 1.5 : 1,
        pb: level >= 3 ? 1.5 : 0.5,
        backgroundColor: t.prism.surface.app,
        borderBottom: `1px solid ${t.prism.border.hairline}`,
        ...(collapsed
          ? {
              position: 'absolute',
              left: 0,
              right: 0,
              top: 0,
              zIndex: t.zIndex.appBar,
              boxShadow: t.prism.elevation[2],
            }
          : {}),
      })}
    >
      {groups.map((g, gi) => (
        <Box
          key={g.name}
          role="group"
          aria-label={g.name}
          data-testid={`ribbon-group-${g.name.toLowerCase().replace(/[^a-z0-9]+/g, '-')}`}
          sx={(t: Theme) => ({
            display: 'flex',
            flexDirection: 'column',
            justifyContent: 'space-between',
            flex: 'none',
            minWidth: 0,
            pl: gi === 0 ? 0 : 2.5,
            pr: 2.5,
            borderRight: gi === groups.length - 1 ? 'none' : `1px solid ${t.prism.border.hairline}`,
          })}
        >
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5, height: 32 }}>{g.items.map(renderCommand)}</Box>
          {level < 3 && (
            <Typography
              data-testid="ribbon-group-label"
              sx={(t: Theme) => ({
                fontSize: '12px',
                lineHeight: '16px',
                textAlign: 'center',
                color: t.prism.text.secondary,
                whiteSpace: 'nowrap',
                pb: 0.5,
              })}
            >
              {g.name}
            </Typography>
          )}
        </Box>
      ))}
      {overflowEntries.length > 0 && (
        <Box sx={{ ml: 'auto', flex: 'none', display: 'flex', alignItems: 'flex-start', pl: 2 }}>
          <Tooltip title="More commands">
            <Box
              component="button"
              type="button"
              data-testid="ribbon-overflow"
              data-roving
              onMouseDown={(e: React.MouseEvent) => {
                if (tab === 'file' || tab === 'format') e.preventDefault();
              }}
              aria-label="More commands"
              aria-haspopup="menu"
              aria-expanded={Boolean(overflowAnchor)}
              tabIndex={roving === '__overflow' ? 0 : -1}
              onFocus={() => setRovingId('__overflow')}
              onClick={(e: React.MouseEvent<HTMLElement>) => setOverflowAnchor(e.currentTarget)}
              sx={(t: Theme) => ({
                height: CMD_HEIGHT,
                px: 2,
                display: 'inline-flex',
                alignItems: 'center',
                border: '1px solid transparent',
                borderRadius: `${t.prism.radius.control}px`,
                backgroundColor: 'transparent',
                color: t.prism.text.primary,
                cursor: 'pointer',
                '&:hover': { backgroundColor: t.prism.action.hover },
              })}
            >
              <MoreHorizIcon sx={{ fontSize: 18 }} />
            </Box>
          </Tooltip>
        </Box>
      )}
    </Box>
  );

  const menuItems = (
    items: MenuEntry[],
    onClose: () => void,
    disabled = false,
  ): React.ReactNode[] =>
    items.map((m) => {
      const Icon = m.icon;
      return (
        <MenuItem
          key={m.id}
          data-testid={m.testid}
          data-cmd={m.id}
          disabled={disabled || m.enabled === false}
          selected={m.pressed === true}
          onClick={() => {
            onClose();
            m.run();
            afterRun();
          }}
        >
          {Icon && (
            <ListItemIcon sx={{ minWidth: 28 }}>
              <Icon sx={{ fontSize: 16 }} />
            </ListItemIcon>
          )}
          <ListItemText
            primary={m.label}
            secondary={m.help}
            primaryTypographyProps={{ fontSize: '13px' }}
            secondaryTypographyProps={{ fontSize: '12px', sx: { maxWidth: 300, whiteSpace: 'normal' } }}
          />
          {m.shortcut && (
            <Typography sx={(t: Theme) => ({ ml: 4, fontSize: '12px', color: t.prism.text.secondary })}>{m.shortcut}</Typography>
          )}
          {m.pressed && <CheckIcon sx={{ fontSize: 16, ml: 2 }} />}
        </MenuItem>
      );
    });

  return (
    <Box ref={rootRef} data-testid="facet-ribbon" data-collapsed={collapsed ? 'true' : 'false'} sx={{ flex: 'none', position: 'relative' }}>
      <RibbonTabs
        commands={commands}
        tab={tab}
        ticketId={ticketId}
        hasFile={hasFile}
        hasFormat={hasFormat}
        collapsed={collapsed}
        onSelectTab={selectTab}
        {...projectProps}
      />
      {collapsed ? <Box sx={{ height: 0, position: 'relative' }}>{peek && commandRow}</Box> : commandRow}

      <Menu
        anchorEl={menu?.anchor ?? null}
        open={menu !== null}
        transitionDuration={0}
        onClose={() => setMenu(null)}
        slotProps={{ list: { 'aria-label': 'Menu', dense: false } as object }}
      >
        {menu && menuItems(menu.items, () => setMenu(null))}
      </Menu>
      <Menu
        anchorEl={overflowAnchor}
        open={Boolean(overflowAnchor)}
        transitionDuration={0}
        onClose={() => setOverflowAnchor(null)}
        anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }}
        transformOrigin={{ vertical: 'top', horizontal: 'right' }}
      >
        {overflowEntries.map((o) => {
          const Icon = o.entry?.icon ?? o.cmd.icon;
          const enabled = o.entry ? o.cmd.enabled && o.entry.enabled !== false : o.cmd.enabled;
          return (
            <MenuItem
              key={o.key}
              data-cmd={o.entry ? o.entry.id : o.cmd.id}
              data-testid={o.entry?.testid ?? o.cmd.testid}
              disabled={!enabled}
              onClick={() => {
                setOverflowAnchor(null);
                (o.entry ?? o.cmd).run();
                afterRun();
              }}
            >
              <ListItemIcon sx={{ minWidth: 28 }}>
                <Icon sx={{ fontSize: 16 }} />
              </ListItemIcon>
              <ListItemText primary={o.label} primaryTypographyProps={{ fontSize: '13px' }} />
              {o.cmd.shortcut && !o.entry && (
                <Typography sx={(t: Theme) => ({ ml: 4, fontSize: '12px', color: t.prism.text.secondary })}>{o.cmd.shortcut}</Typography>
              )}
            </MenuItem>
          );
        })}
      </Menu>
    </Box>
  );
};
