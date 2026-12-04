// The one control for choosing a model, everywhere: a button that reads "Haiku 5.5 · via Claude
// Code" and opens a searchable list grouped by the AI coding tool that runs each model.
import React from 'react';
import { Box, Button, InputBase, Popover, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import CheckIcon from '@mui/icons-material/Check';
import SearchIcon from '@mui/icons-material/Search';
import RefreshOutlinedIcon from '@mui/icons-material/RefreshOutlined';
import { STATUS_VAR } from '../../theme/tokens';
import type { HarnessInfo, ModelEntry } from '../../types/prism';
import { harnessWords, modelDisplayName, toolVersionWords } from '../../utils/words';
import { openSettingsAt } from '../settings/settingsSections';
import { isTypedModel, rememberTypedModel, useModelCatalog } from './useModelCatalog';
import { LoadingState } from '../common/LoadingState';
import { EmptyState } from '../common/EmptyState';
import SearchOffOutlinedIcon from '@mui/icons-material/SearchOffOutlined';

export interface ModelChoice {
  /** The model id; empty when "Same as ..." was chosen. */
  model: string;
  /** The tool that runs it; empty when "Same as ..." was chosen. */
  harness: string;
}

export interface ModelPickerProps {
  /** The chosen model id; empty means "same as" the inherited choice. */
  value: string;
  /** The tool the value runs through, when the caller stores one. */
  harness?: string;
  onChange: (choice: ModelChoice) => void;
  testId: string;
  /** The accessible name, e.g. "Who builds T-04". */
  label: string;
  workspaceRoot?: string;
  /** The tool a typed id runs through, and the one a value without a tool is assumed to use. */
  defaultHarness?: string;
  /** Adds a "Same as <what>" row; `model`/`harness` are what it resolves to. */
  inherit?: { what: string; model: string; harness?: string };
  disabled?: boolean;
  /** Only this tool's models can be chosen (a ticket runs on the project's tool): the other tools
   *  that were found are greyed, with a link to where the project's tool is changed. */
  lockHarness?: string;
  compact?: boolean;
  fullWidth?: boolean;
  minWidth?: number;
}

interface Row {
  entry: ModelEntry;
  typed: boolean;
  current: boolean;
}

const mono = (t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px', color: t.prism.text.secondary });

const chipSx =
  (tone: 'ok' | 'error' | 'neutral' | 'usage') =>
  (t: Theme) => ({
    display: 'inline-flex',
    alignItems: 'center',
    height: 20,
    px: 0.75,
    fontSize: '12px',
    borderRadius: `${t.prism.radius.pill}px`,
    whiteSpace: 'nowrap',
    flex: 'none',
    color: tone === 'neutral' ? t.prism.text.secondary : STATUS_VAR[tone].fg,
    bgcolor: tone === 'neutral' ? t.prism.surface.sunken : STATUS_VAR[tone].bg,
    border: `1px solid ${tone === 'neutral' ? t.prism.border.hairline : STATUS_VAR[tone].border}`,
  });

export const ModelPicker: React.FC<ModelPickerProps> = ({
  value,
  harness: harnessProp,
  onChange,
  testId,
  label,
  workspaceRoot,
  defaultHarness,
  inherit,
  disabled,
  lockHarness,
  compact,
  fullWidth = true,
  minWidth = 200,
}) => {
  const catalog = useModelCatalog(workspaceRoot);
  const [anchor, setAnchor] = React.useState<HTMLElement | null>(null);
  const [query, setQuery] = React.useState('');
  const [showMissing, setShowMissing] = React.useState(false);
  const [typedText, setTypedText] = React.useState('');
  const [active, setActive] = React.useState(0);
  const searchRef = React.useRef<HTMLInputElement>(null);
  const listId = `${testId}-listbox`;
  const open = Boolean(anchor);

  const foundTools = catalog.harnesses.filter((h) => h.found);
  const fallbackHarness = lockHarness || defaultHarness || foundTools[0]?.name || 'claude';
  const lockedOut = (tool: string) => Boolean(lockHarness) && tool !== lockHarness;
  // A locked picker's value runs on the locked tool, whichever other tool lists the same id.
  const valueEntry =
    catalog.entries.find((e) => e.id === value && e.harness === (harnessProp ?? lockHarness)) ??
    catalog.entries.find((e) => e.id === value);
  const valueHarness = lockHarness || valueEntry?.harness || harnessProp || fallbackHarness;
  const inheritHarness = inherit
    ? (inherit.harness ?? catalog.entries.find((e) => e.id === inherit.model)?.harness ?? fallbackHarness)
    : fallbackHarness;

  // Every row, with the chosen model added when no tool reported it.
  const entries = React.useMemo(() => {
    const list = [...catalog.entries];
    if (value && !list.some((e) => e.id === value)) {
      list.push({
        id: value,
        display_name: modelDisplayName(value, catalog.entries),
        family: 'other',
        harness: valueHarness,
        source: isTypedModel(workspaceRoot, value) ? 'typed' : 'configured',
        found: false,
      });
    }
    return list;
  }, [catalog.entries, value, valueHarness, workspaceRoot]);

  const q = query.trim().toLowerCase();
  const matches = (e: ModelEntry) =>
    !q ||
    e.id.toLowerCase().includes(q) ||
    modelDisplayName(e.id, entries).toLowerCase().includes(q) ||
    harnessWords(e.harness).toLowerCase().includes(q);

  const toolNames = [
    ...new Set([...catalog.harnesses.map((h) => h.name), ...entries.map((e) => e.harness)]),
  ];
  const toolInfo = (name: string): HarnessInfo =>
    catalog.harnesses.find((h) => h.name === name) ?? {
      name,
      display_name: harnessWords(name),
      found: entries.some((e) => e.harness === name && e.found),
      version: null,
      path: null,
      experimental: false,
    };
  const groups = toolNames
    .map((name) => ({
      tool: toolInfo(name),
      rows: entries
        .filter((e) => e.harness === name && matches(e))
        .map<Row>((e) => ({
          entry: e,
          typed: e.source === 'typed' || isTypedModel(workspaceRoot, e.id),
          current: e.id === value && e.harness === valueHarness,
        })),
    }))
    .filter((g) => g.rows.length > 0 || (!q && !g.tool.found));
  const foundGroups = groups.filter((g) => g.tool.found || g.rows.some((r) => r.current && r.entry.found));
  const missingGroups = groups.filter((g) => !foundGroups.includes(g));

  const inheritVisible = inherit && (!q || `same as ${inherit.what}`.toLowerCase().includes(q));
  // The rows the arrow keys move over, in order.
  const options: Array<{ id: string; choice: ModelChoice }> = [];
  // The DOM id of a row: unique even when two tools offer the same model id.
  const rowDomId = (harness: string, id: string) => `${testId}-row-${harness}-${id}`;
  if (inheritVisible) options.push({ id: `${testId}-inherit`, choice: { model: '', harness: '' } });
  for (const g of foundGroups) {
    for (const r of g.rows) {
      if ((r.entry.found || r.current) && (!lockedOut(r.entry.harness) || r.current)) {
        options.push({
          id: rowDomId(r.entry.harness, r.entry.id),
          choice: { model: r.entry.id, harness: r.entry.harness },
        });
      }
    }
  }
  const activeIdx = Math.min(active, Math.max(options.length - 1, 0));

  const close = () => setAnchor(null);
  const pick = (choice: ModelChoice) => {
    onChange(choice);
    close();
  };
  const useTyped = () => {
    const id = typedText.trim();
    if (!id) return;
    rememberTypedModel(workspaceRoot, id);
    pick({ model: id, harness: lockHarness || valueHarness });
  };

  const onOpen = (e: React.MouseEvent<HTMLElement>) => {
    setAnchor(e.currentTarget);
    setQuery('');
    setTypedText('');
    setShowMissing(false);
    setActive(0);
    catalog.revalidate();
  };

  const onSearchKey = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive(Math.min(activeIdx + 1, options.length - 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(Math.max(activeIdx - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (options[activeIdx]) pick(options[activeIdx].choice);
    }
  };

  React.useEffect(() => {
    if (!open) return;
    document.getElementById(options[activeIdx]?.id ?? '')?.scrollIntoView?.({ block: 'nearest' });
  }, [open, activeIdx, options]);

  // What the closed button reads.
  const inherited = !value && inherit;
  const shownModel = inherited ? inherit.model : value;
  const shownHarness = inherited ? inheritHarness : valueHarness;
  const shownEntry =
    catalog.entries.find((e) => e.id === shownModel && e.harness === shownHarness) ??
    catalog.entries.find((e) => e.id === shownModel);
  const toolName = harnessWords(shownHarness);
  const name = shownModel ? modelDisplayName(shownModel, catalog.entries) : 'Choose a model';
  const typedNow = Boolean(shownModel) && (shownEntry?.source === 'typed' || isTypedModel(workspaceRoot, shownModel));

  const optionRow = (
    domId: string,
    testid: string,
    selected: boolean,
    isActive: boolean,
    disabledRow: boolean,
    onClick: () => void,
    children: React.ReactNode,
    extra: Record<string, string | undefined> = {},
  ) => (
    <Box
      key={domId}
      id={domId}
      role="option"
      aria-selected={selected}
      aria-disabled={disabledRow || undefined}
      data-testid={testid}
      data-active={isActive ? 'true' : undefined}
      onClick={disabledRow ? undefined : onClick}
      onMouseMove={() => {
        const i = options.findIndex((o) => o.id === domId);
        if (i >= 0 && i !== activeIdx) setActive(i);
      }}
      {...extra}
      sx={(t: Theme) => ({
        display: 'flex',
        alignItems: 'center',
        gap: 1,
        minHeight: 40,
        px: 1,
        py: 0.5,
        borderRadius: `${t.prism.radius.control}px`,
        cursor: disabledRow ? 'default' : 'pointer',
        opacity: disabledRow ? 0.7 : 1,
        bgcolor: isActive ? t.prism.action.hover : selected ? t.prism.action.selected : 'transparent',
      })}
    >
      {children}
    </Box>
  );

  return (
    <>
      <Button
        data-testid={testId}
        data-model={value}
        data-harness={valueHarness}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        disabled={disabled}
        onClick={onOpen}
        endIcon={<ExpandMoreIcon />}
        sx={(t: Theme) => ({
          justifyContent: 'space-between',
          textAlign: 'left',
          textTransform: 'none',
          width: fullWidth ? '100%' : undefined,
          minWidth,
          minHeight: compact ? t.prism.control.compact : t.prism.control.default + (inherited ? 6 : 0),
          px: 1,
          py: inherited ? 0.25 : 0,
          color: inherited ? t.prism.text.secondary : t.prism.text.primary,
          border: `1px solid ${t.prism.border.strong}`,
          borderRadius: `${t.prism.radius.control}px`,
          bgcolor: t.prism.surface.paper,
          fontWeight: 400,
          '&:hover': { bgcolor: t.prism.action.hover },
        })}
      >
        <Box sx={{ display: 'flex', flexDirection: 'column', minWidth: 0, alignItems: 'flex-start' }}>
          <Box component="span" sx={{ fontSize: compact ? '12px' : '13px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', maxWidth: '100%' }}>
            {shownModel ? (
              <>
                <strong style={{ fontWeight: 600 }}>{name}</strong>
                {' · '}via {toolName}
                {typedNow && ' (typed)'}
              </>
            ) : (
              name
            )}
          </Box>
          {inherited && (
            <Box component="span" sx={{ fontSize: '12px' }}>
              Same as {inherit.what}
            </Box>
          )}
          {/* What the button is for, for a screen reader; the name starts with what it shows. */}
          <Box component="span" sx={{ position: 'absolute', width: 1, height: 1, overflow: 'hidden', clip: 'rect(0 0 0 0)' }}>
            {`, ${label}`}
          </Box>
        </Box>
      </Button>
      <Popover
        open={open}
        anchorEl={anchor}
        onClose={close}
        transitionDuration={0}
        slotProps={{
          paper: {
            sx: { width: 348, maxHeight: 500, display: 'flex', flexDirection: 'column' },
            'data-testid': `${testId}-popover`,
          } as object,
        }}
        TransitionProps={{ onEntered: () => searchRef.current?.focus() }}
        disableRestoreFocus={false}
      >
        <Box sx={{ p: 1, display: 'flex', alignItems: 'center', gap: 1, borderBottom: (t: Theme) => `1px solid ${t.prism.border.hairline}` }}>
          <SearchIcon fontSize="small" aria-hidden />
          <InputBase
            autoFocus
            fullWidth
            placeholder="Search models"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
            onKeyDown={onSearchKey}
            inputRef={searchRef}
            inputProps={{
              'data-testid': `${testId}-search`,
              'aria-label': 'Search models',
              role: 'combobox',
              'aria-expanded': true,
              'aria-controls': listId,
              'aria-activedescendant': options[activeIdx]?.id,
            }}
            sx={{ fontSize: '13px' }}
          />
          <Button
            size="small"
            data-testid={`${testId}-refresh`}
            aria-label="Refresh the model list"
            title="Refresh the model list"
            disabled={catalog.refreshing}
            onClick={() => void catalog.refresh()}
            sx={{ minWidth: 28, width: 28, height: 28, p: 0 }}
          >
            <RefreshOutlinedIcon fontSize="small" />
          </Button>
        </Box>
        <Box
          id={listId}
          role="listbox"
          aria-label={label}
          sx={{ overflowY: 'auto', p: 0.75, flex: 1, minHeight: 0 }}
        >
          {catalog.loading && (
            <LoadingState testId="model-picker-loading" size="compact" text="Looking for models…" />
          )}
          {inheritVisible &&
            optionRow(
              `${testId}-inherit`,
              `${testId}-inherit`,
              !value,
              options[activeIdx]?.id === `${testId}-inherit`,
              false,
              () => pick({ model: '', harness: '' }),
              <Box sx={{ flex: 1, minWidth: 0 }}>
                <Typography sx={{ fontSize: '13px' }}>Same as {inherit.what}</Typography>
                <Typography sx={{ fontSize: '12px', color: 'text.secondary' }}>
                  {modelDisplayName(inherit.model, entries)} · via {harnessWords(inheritHarness)}
                </Typography>
              </Box>,
            )}
          {foundGroups.map((g) => (
            <Box key={g.tool.name} role="group" aria-label={g.tool.display_name} data-testid={`model-picker-group-${g.tool.name}`}>
              <GroupHeader tool={g.tool} />
              {lockedOut(g.tool.name) && (
                <Typography sx={{ fontSize: '12px', px: 1, pb: 0.5, color: 'text.secondary' }} data-testid={`${testId}-locked-${g.tool.name}`}>
                  This project uses {harnessWords(lockHarness ?? '')}.{' '}
                  <Box
                    component="button"
                    type="button"
                    data-testid={`${testId}-locked-link-${g.tool.name}`}
                    onClick={() => {
                      close();
                      openSettingsAt('ai');
                    }}
                    sx={{ all: 'unset', cursor: 'pointer', textDecoration: 'underline', color: 'primary.main' }}
                  >
                    Change it in Settings › AI tools and models
                  </Box>
                </Typography>
              )}
              {g.rows.map((r) =>
                optionRow(
                  rowDomId(r.entry.harness, r.entry.id),
                  `model-picker-option-${r.entry.id}`,
                  r.current,
                  options[activeIdx]?.id === rowDomId(r.entry.harness, r.entry.id),
                  (!r.entry.found && !r.current) || (lockedOut(r.entry.harness) && !r.current),
                  () => pick({ model: r.entry.id, harness: r.entry.harness }),
                  <RowBody row={r} entries={entries} />,
                  { 'data-harness': r.entry.harness },
                ),
              )}
            </Box>
          ))}
          {foundGroups.length === 0 && !catalog.loading && (
            <EmptyState
              testId="model-picker-empty"
              size="compact"
              icon={<SearchOffOutlinedIcon fontSize="small" />}
              title={q ? 'No model matches that.' : 'No AI coding tool was found on this computer.'}
              sentence={q ? 'Try fewer letters, or clear the search.' : 'Install one, then choose Check again in Settings.'}
            />
          )}
          {missingGroups.length > 0 && (
            <Box sx={{ mt: 0.5 }}>
              <Button
                size="small"
                data-testid="model-picker-show-missing"
                aria-expanded={showMissing}
                onClick={() => setShowMissing((v) => !v)}
                sx={{ textTransform: 'none', fontSize: '12px' }}
              >
                {showMissing ? 'Hide' : 'Show'} tools that were not found ({missingGroups.length})
              </Button>
              {showMissing &&
                missingGroups.map((g) => (
                  <Box
                    key={g.tool.name}
                    role="group"
                    aria-label={g.tool.display_name}
                    data-testid={`model-picker-group-${g.tool.name}`}
                    sx={{ opacity: 0.7 }}
                  >
                    <GroupHeader tool={g.tool} />
                    {g.rows.length === 0 ? (
                      <Typography sx={{ fontSize: '12px', px: 1, pb: 0.5, color: 'text.secondary' }}>
                        Not found on this computer. Install it, then look again in Settings, AI tools.
                      </Typography>
                    ) : (
                      g.rows.map((r) =>
                        optionRow(
                          rowDomId(r.entry.harness, r.entry.id),
                          `model-picker-option-${r.entry.id}`,
                          r.current,
                          false,
                          true,
                          () => undefined,
                          <RowBody row={r} entries={entries} />,
                        ),
                      )
                    )}
                  </Box>
                ))}
            </Box>
          )}
        </Box>
        <Box sx={{ p: 1, borderTop: (t: Theme) => `1px solid ${t.prism.border.hairline}`, display: 'flex', gap: 1 }}>
          <InputBase
            placeholder="Type a model id…"
            value={typedText}
            onChange={(e) => setTypedText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                useTyped();
              }
            }}
            inputProps={{ 'data-testid': 'model-picker-typed-input', 'aria-label': 'Type a model id' }}
            sx={(t: Theme) => ({
              flex: 1,
              px: 1,
              height: 30,
              fontFamily: t.prism.font.mono,
              fontSize: '12px',
              border: `1px solid ${t.prism.border.strong}`,
              borderRadius: `${t.prism.radius.control}px`,
            })}
          />
          <Button
            size="small"
            variant="outlined"
            data-testid="model-picker-typed-use"
            disabled={!typedText.trim()}
            onClick={useTyped}
          >
            Use
          </Button>
        </Box>
      </Popover>
    </>
  );
};

const GroupHeader: React.FC<{ tool: HarnessInfo }> = ({ tool }) => (
  <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, px: 1, pt: 1, pb: 0.5 }}>
    <Typography sx={{ fontSize: '12px', fontWeight: 600, color: 'text.secondary' }}>{tool.display_name}</Typography>
    <Box component="span" data-testid={`model-picker-tool-chip-${tool.name}`} sx={chipSx(tool.found ? 'ok' : 'neutral')}>
      {tool.found ? (tool.version ? `Found · ${toolVersionWords(tool.version, tool)}` : 'Found') : 'Not found'}
    </Box>
    {tool.experimental && (
      <Box component="span" sx={chipSx('usage')}>
        Experimental
      </Box>
    )}
  </Box>
);

const RowBody: React.FC<{ row: Row; entries: ModelEntry[] }> = ({ row, entries }) => (
  <>
    <Box sx={{ flex: 1, minWidth: 0 }}>
      <Typography sx={{ fontSize: '13px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
        <strong style={{ fontWeight: 600 }}>{modelDisplayName(row.entry.id, entries)}</strong>
        {' · '}via {harnessWords(row.entry.harness)}
      </Typography>
      <Typography sx={mono} noWrap>
        {row.entry.id}
      </Typography>
    </Box>
    {row.typed && (
      <Box component="span" sx={chipSx('neutral')}>
        Typed
      </Box>
    )}
    {!row.entry.found && !row.typed && (
      <Box component="span" sx={chipSx('error')}>
        Not found on this computer
      </Box>
    )}
    {row.current && <CheckIcon fontSize="small" aria-label="Chosen" />}
  </>
);
