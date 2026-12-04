import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Box, Checkbox, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import FolderOutlinedIcon from '@mui/icons-material/FolderOutlined';
import InsertDriveFileOutlinedIcon from '@mui/icons-material/InsertDriveFileOutlined';
import { scopeTree, suggestScope } from '../../api/prismClient';
import type { ScopeTreeNode } from '../../types/prism';
import { ancestorsOf, formatFiles, parentOf, tierState, type Selection, type Tier } from './scopeModel';

/** The repository's tree, one level at a time: a level is read when it is first opened. */
export function useRepoTree(root: string | undefined) {
  const [levels, setLevels] = useState<Record<string, ScopeTreeNode[]>>({});
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const asked = useRef<Set<string>>(new Set());

  useEffect(() => {
    asked.current = new Set();
    setLevels({});
    setExpanded(new Set());
    setError(null);
  }, [root]);

  const ensure = useCallback(
    async (dir: string): Promise<void> => {
      if (asked.current.has(dir)) return;
      asked.current.add(dir);
      try {
        const nodes = await scopeTree(dir, root);
        setLevels((prev) => ({ ...prev, [dir]: nodes }));
      } catch (err) {
        asked.current.delete(dir);
        setError(err instanceof Error ? err.message : String(err));
      }
    },
    [root],
  );

  useEffect(() => {
    void ensure('');
  }, [ensure]);

  const toggle = useCallback(
    (dir: string) => {
      setExpanded((prev) => {
        const next = new Set(prev);
        if (next.has(dir)) next.delete(dir);
        else {
          next.add(dir);
          void ensure(dir);
        }
        return next;
      });
    },
    [ensure],
  );

  const open = useCallback(
    async (dirs: string[]) => {
      await Promise.all(dirs.map((d) => ensure(d)));
      setExpanded((prev) => new Set([...prev, ...dirs]));
    },
    [ensure],
  );

  /** Files in a folder or file, when its level has been read. */
  const filesOf = useCallback(
    (path: string): number | null => levels[parentOf(path)]?.find((n) => n.path === path)?.files ?? null,
    [levels],
  );
  const total = useMemo(() => (levels[''] ?? []).reduce((n, node) => n + node.files, 0), [levels]);

  return { levels, expanded, error, ensure, toggle, open, filesOf, total };
}

export type RepoTree = ReturnType<typeof useRepoTree>;

interface Row {
  node: ScopeTreeNode;
  level: number;
}

interface ScopeTreeProps {
  tree: RepoTree;
  selection: Selection;
  onToggle: (path: string, tier: Tier) => void;
  /** Words to narrow the tree to; folders that match are opened. */
  query: string;
  root?: string;
}

const COLS = 'minmax(0, 1fr) 76px 76px 76px';

/** The tree with two boxes per row, as a grid: arrows move, Space ticks "May change", R ticks "Can read". */
export const ScopeTree: React.FC<ScopeTreeProps> = ({ tree, selection, onToggle, query, root }) => {
  const { levels, expanded, toggle, open } = tree;
  const [match, setMatch] = useState<string[] | null>(null);
  const gridRef = useRef<HTMLDivElement | null>(null);
  const q = query.trim().toLowerCase();

  // A search opens the folders it finds; the box narrows what is shown to those and their paths.
  useEffect(() => {
    if (!q) {
      setMatch(null);
      return undefined;
    }
    let live = true;
    const timer = window.setTimeout(() => {
      void suggestScope(q, root)
        .then(async (found) => {
          if (!live) return;
          const paths = found.map((f) => f.path);
          await open([...new Set(paths.flatMap((p) => ancestorsOf(p)))]);
          if (live) setMatch(paths);
        })
        .catch(() => live && setMatch([]));
    }, 150);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [q, root, open]);

  const rows = useMemo(() => {
    const out: Row[] = [];
    const walk = (dir: string, level: number) => {
      for (const node of levels[dir] ?? []) {
        out.push({ node, level });
        if (node.is_dir && expanded.has(node.path)) walk(node.path, level + 1);
      }
    };
    walk('', 1);
    if (!q) return out;
    const wanted = new Set<string>();
    for (const r of out) {
      const hit = r.node.name.toLowerCase().includes(q) || (match ?? []).includes(r.node.path);
      if (hit) {
        wanted.add(r.node.path);
        for (const a of ancestorsOf(r.node.path)) wanted.add(a);
      }
    }
    return out.filter((r) => wanted.has(r.node.path));
  }, [levels, expanded, q, match]);

  const focusRow = (path: string) => {
    const el = Array.from(gridRef.current?.querySelectorAll<HTMLElement>('[role="row"][data-path]') ?? []).find(
      (e) => e.dataset.path === path,
    );
    el?.focus();
  };

  const onRowKey = (e: React.KeyboardEvent, row: Row, index: number) => {
    if (e.target !== e.currentTarget) return;
    const { node } = row;
    const go = (i: number) => {
      const target = rows[Math.max(0, Math.min(rows.length - 1, i))];
      if (target) focusRow(target.node.path);
    };
    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault();
        go(index + 1);
        break;
      case 'ArrowUp':
        e.preventDefault();
        go(index - 1);
        break;
      case 'Home':
        e.preventDefault();
        go(0);
        break;
      case 'End':
        e.preventDefault();
        go(rows.length - 1);
        break;
      case 'ArrowRight':
        e.preventDefault();
        if (node.is_dir && !expanded.has(node.path)) toggle(node.path);
        else go(index + 1);
        break;
      case 'ArrowLeft':
        e.preventDefault();
        if (node.is_dir && expanded.has(node.path)) toggle(node.path);
        else if (node.path.includes('/')) focusRow(parentOf(node.path));
        break;
      case ' ':
        e.preventDefault();
        onToggle(node.path, 'change');
        break;
      case 'r':
      case 'R':
        e.preventDefault();
        onToggle(node.path, 'read');
        break;
      default:
    }
  };

  const [rovingPath, setRovingPath] = useState<string | null>(null);
  const roving = rows.some((r) => r.node.path === rovingPath) ? rovingPath : (rows[0]?.node.path ?? null);

  const box = (row: Row, tier: Tier) => {
    const state = tierState(row.node.path, selection[tier]);
    const label = tier === 'change' ? 'May change' : 'Can read';
    return (
      <Checkbox
        size="small"
        checked={state === 'on' || state === 'inherited'}
        indeterminate={state === 'partial'}
        disabled={state === 'inherited'}
        onChange={() => onToggle(row.node.path, tier)}
        inputProps={{
          'aria-label': `${label}: ${row.node.path}`,
          'data-testid': `scope-${tier}-${row.node.path}`,
          tabIndex: -1,
        } as React.InputHTMLAttributes<HTMLInputElement>}
        sx={{ p: 0.5 }}
      />
    );
  };

  return (
    <Box
      ref={gridRef}
      role="treegrid"
      aria-label="Folders of the repository"
      aria-multiselectable="true"
      data-testid="scope-tree"
      sx={(t: Theme) => ({
        border: `1px solid ${t.prism.border.hairline}`,
        borderRadius: `${t.prism.radius.card}px`,
        bgcolor: t.prism.surface.raised,
        overflow: 'auto',
        maxHeight: 340,
        minHeight: 160,
      })}
    >
      <Box
        role="row"
        sx={(t: Theme) => ({
          display: 'grid',
          gridTemplateColumns: COLS,
          alignItems: 'center',
          position: 'sticky',
          top: 0,
          zIndex: 1,
          bgcolor: t.prism.surface.sunken,
          borderBottom: `1px solid ${t.prism.border.hairline}`,
          fontSize: '12px',
          color: t.prism.text.secondary,
        })}
      >
        <Box role="columnheader" sx={{ px: 2, py: 1 }}>
          Folder
        </Box>
        <Box role="columnheader" sx={{ textAlign: 'center' }}>
          May change
        </Box>
        <Box role="columnheader" sx={{ textAlign: 'center' }}>
          Can read
        </Box>
        <Box role="columnheader" sx={{ textAlign: 'right', pr: 2 }}>
          Files
        </Box>
      </Box>
      {tree.error && (
        <Typography role="alert" sx={(t: Theme) => ({ p: 2, fontSize: '13px', color: t.prism.status.error.fg })}>
          {tree.error}
        </Typography>
      )}
      {rows.length === 0 && !tree.error && (
        <Typography data-testid="scope-tree-empty" sx={(t: Theme) => ({ p: 2, fontSize: '13px', color: t.prism.text.secondary })}>
          {q ? 'No folder matches that.' : 'Reading the folders…'}
        </Typography>
      )}
      {rows.map((row, index) => {
        const { node } = row;
        const isOpen = expanded.has(node.path);
        return (
          <Box
            key={node.path}
            role="row"
            tabIndex={roving === node.path ? 0 : -1}
            data-path={node.path}
            data-testid={`scope-row-node-${node.path}`}
            aria-level={row.level}
            aria-expanded={node.is_dir ? isOpen : undefined}
            onFocus={(e: React.FocusEvent) => {
              if (e.target === e.currentTarget) setRovingPath(node.path);
            }}
            onKeyDown={(e: React.KeyboardEvent) => onRowKey(e, row, index)}
            sx={(t: Theme) => ({
              display: 'grid',
              gridTemplateColumns: COLS,
              alignItems: 'center',
              minHeight: 32,
              '&:hover': { bgcolor: t.prism.action.hover },
              '&:focus-visible': { outline: `2px solid ${t.prism.accent.fg}`, outlineOffset: -2 },
            })}
          >
            <Box role="gridcell" sx={{ display: 'flex', alignItems: 'center', gap: 0.5, pl: 1 + (row.level - 1) * 3, minWidth: 0 }}>
              {node.is_dir ? (
                <Box
                  component="button"
                  type="button"
                  tabIndex={-1}
                  data-testid={`scope-expand-${node.path}`}
                  aria-label={`${isOpen ? 'Hide' : 'Show'} what is inside ${node.path}`}
                  onClick={() => toggle(node.path)}
                  sx={(t: Theme) => ({
                    width: 24,
                    height: 24,
                    p: 0,
                    border: 0,
                    flex: 'none',
                    bgcolor: 'transparent',
                    color: t.prism.text.secondary,
                    cursor: 'pointer',
                    display: 'grid',
                    placeItems: 'center',
                    borderRadius: `${t.prism.radius.control}px`,
                  })}
                >
                  {isOpen ? <ExpandMoreIcon sx={{ fontSize: 18 }} /> : <ChevronRightIcon sx={{ fontSize: 18 }} />}
                </Box>
              ) : (
                <Box sx={{ width: 24, flex: 'none' }} />
              )}
              {node.is_dir ? (
                <FolderOutlinedIcon aria-hidden sx={{ fontSize: 16, flex: 'none' }} />
              ) : (
                <InsertDriveFileOutlinedIcon aria-hidden sx={{ fontSize: 16, flex: 'none' }} />
              )}
              <Typography
                component="span"
                sx={(t: Theme) => ({
                  fontFamily: t.prism.font.mono,
                  fontSize: '13px',
                  overflow: 'hidden',
                  textOverflow: 'ellipsis',
                  whiteSpace: 'nowrap',
                })}
              >
                {node.name}
              </Typography>
            </Box>
            <Box role="gridcell" sx={{ textAlign: 'center' }}>
              {box(row, 'change')}
            </Box>
            <Box role="gridcell" sx={{ textAlign: 'center' }}>
              {box(row, 'read')}
            </Box>
            <Box
              role="gridcell"
              sx={(t: Theme) => ({ textAlign: 'right', pr: 2, fontSize: '13px', color: t.prism.text.secondary })}
            >
              {formatFiles(node.files)}
            </Box>
          </Box>
        );
      })}
    </Box>
  );
};
