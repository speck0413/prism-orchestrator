// The scope picker: choose the part of a very large repository PRISM works in. Left, a tree (or
// words that find folders); right, the name, what PRISM may change, what it can read, the
// checks and a meter. Nothing here calls a model.
import React, { useEffect, useRef, useState } from 'react';
import {
  Box,
  Button,
  Checkbox,
  Chip,
  Collapse,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  FormControlLabel,
  IconButton,
  InputAdornment,
  LinearProgress,
  TextField,
  ToggleButton,
  ToggleButtonGroup,
  Typography,
} from '@mui/material';
import type { Theme } from '@mui/material/styles';
import CheckCircleOutlineIcon from '@mui/icons-material/CheckCircleOutline';
import CloseIcon from '@mui/icons-material/Close';
import ErrorOutlineIcon from '@mui/icons-material/ErrorOutline';
import ExpandMoreIcon from '@mui/icons-material/ExpandMore';
import SearchIcon from '@mui/icons-material/Search';
import { checkScope, getScope, removeScope, saveScope, suggestScope } from '../../api/prismClient';
import type { ScopeCheckEvent, ScopeCheckReport, ScopeSuggestion, ScopeView } from '../../types/prism';
import { BusyButton } from '../BusyButton';
import { InlineError } from '../common/InlineError';
import { ScopeTree, useRepoTree } from './ScopeTree';
import {
  draftOf,
  emptyDraft,
  formatFiles,
  parentOf,
  scopeIdFrom,
  scopeOfDraft,
  toggleTier,
  type Draft,
  type Tier,
} from './scopeModel';

export interface ScopePickerProps {
  open: boolean;
  /** The folder the scope is saved in and read from; the open project when absent. */
  workspaceRoot?: string;
  projectName: string;
  mode: 'new' | 'edit';
  /** With `mode="edit"`: the scope to change. */
  scopeId?: string;
  /** "Use this scope" saved it. */
  onUse: (scope: ScopeView, notes: string[]) => void;
  /** A scope file was written or removed (also by "Check this scope"): lists should be read again. */
  onChanged?: () => void;
  onClose: () => void;
}

const PHASE_WORDS: Record<string, string> = { setup: 'Set up', ticket: 'Ticket check', milestone: 'Milestone check' };

/** The checks' result, step by step, in words. */
const CheckResult: React.FC<{
  live: ScopeCheckEvent[];
  report: ScopeCheckReport | null;
  running: boolean;
}> = ({ live, report, running }) => {
  const failed = report?.steps.find((s) => !s.passed);
  return (
    <Box data-testid="scope-try-result" role="status" sx={{ display: 'flex', flexDirection: 'column', gap: 0.75, mt: 1 }}>
      {(report ? report.steps : []).map((s, i) => (
        <Box key={`${s.command}-${i}`} data-testid={`scope-try-step-${i}`} data-state={s.passed ? 'passed' : 'failed'} sx={{ display: 'flex', gap: 1, alignItems: 'flex-start' }}>
          {s.passed ? (
            <CheckCircleOutlineIcon aria-hidden sx={(t: Theme) => ({ fontSize: 16, mt: '2px', color: t.prism.status.ok.fg })} />
          ) : (
            <ErrorOutlineIcon aria-hidden sx={(t: Theme) => ({ fontSize: 16, mt: '2px', color: t.prism.status.error.fg })} />
          )}
          <Box sx={{ minWidth: 0 }}>
            <Typography sx={{ fontSize: '13px' }}>
              <strong>{PHASE_WORDS[s.phase] ?? s.phase}</strong> {s.passed ? 'passed' : 'did not pass'} ({s.seconds.toFixed(1)} s)
            </Typography>
            <Typography component="code" sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px', overflowWrap: 'anywhere' })}>
              {s.command}
            </Typography>
            {!s.passed && s.output_tail && (
              <Box
                component="pre"
                data-testid="scope-try-output"
                sx={(t: Theme) => ({
                  m: 0,
                  mt: 0.5,
                  p: 1,
                  fontFamily: t.prism.font.mono,
                  fontSize: '12px',
                  whiteSpace: 'pre-wrap',
                  borderRadius: `${t.prism.radius.control}px`,
                  bgcolor: t.prism.surface.sunken,
                })}
              >
                {s.output_tail}
              </Box>
            )}
          </Box>
        </Box>
      ))}
      {!report &&
        live.map((e, i) => (
          <Typography key={`${e.command}-${i}`} data-testid={`scope-try-live-${i}`} data-state={e.state} sx={{ fontSize: '13px' }}>
            {e.state === 'running' ? 'Running' : e.state === 'passed' ? 'Passed' : 'Did not pass'}:{' '}
            <Typography component="code" sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '12px' })}>
              {e.command}
            </Typography>
          </Typography>
        ))}
      {running && !report && live.length === 0 && (
        <Typography sx={(t: Theme) => ({ fontSize: '13px', color: t.prism.text.secondary })}>Making a temporary folder with only this scope…</Typography>
      )}
      {report && report.steps.length === 0 && (
        <Typography data-testid="scope-try-nothing" sx={(t: Theme) => ({ fontSize: '13px', color: t.prism.text.secondary })}>
          This scope has no checks to try yet. Add one above.
        </Typography>
      )}
      {report && !failed && report.steps.length > 0 && (
        <Typography data-testid="scope-try-ok" sx={(t: Theme) => ({ fontSize: '13px', color: t.prism.status.ok.fg })}>
          Tried it: the checks pass in a folder that holds only this scope ({formatFiles(report.files_on_disk)} files).
        </Typography>
      )}
      {report && failed && (
        <Typography data-testid="scope-try-advice" sx={(t: Theme) => ({ fontSize: '13px', color: t.prism.text.secondary })}>
          The check could not pass with only this scope in the folder. Add the folder it needs under “Kept so the checks can run”, change
          the check, or copy the whole repository into each ticket's folder.
        </Typography>
      )}
    </Box>
  );
};

function sumTopmost(paths: string[], filesOf: (p: string) => number | null): number {
  const top = paths.filter((p) => !paths.some((o) => o !== p && p.startsWith(`${o}/`)));
  return top.reduce((n, p) => n + (filesOf(p) ?? 0), 0);
}

export const ScopePicker: React.FC<ScopePickerProps> = ({
  open,
  workspaceRoot,
  projectName,
  mode,
  scopeId,
  onUse,
  onChanged,
  onClose,
}) => {
  const tree = useRepoTree(open ? workspaceRoot : undefined);
  const [draft, setDraft] = useState<Draft>(emptyDraft());
  const [base, setBase] = useState<ScopeView | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [view, setView] = useState<'pick' | 'describe'>('pick');
  const [query, setQuery] = useState('');
  const [describe, setDescribe] = useState('');
  const [finding, setFinding] = useState(false);
  const [found, setFound] = useState<{ item: ScopeSuggestion; choice: 'change' | 'read' | 'none' }[] | null>(null);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [nameProblem, setNameProblem] = useState<string | null>(null);
  const [savedId, setSavedId] = useState<string | null>(null);
  const [trying, setTrying] = useState(false);
  const [live, setLive] = useState<ScopeCheckEvent[]>([]);
  const [report, setReport] = useState<ScopeCheckReport | null>(null);
  const [advanced, setAdvanced] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const nameRef = useRef<HTMLInputElement | null>(null);

  // A fresh picker each time it opens.
  useEffect(() => {
    if (!open) return undefined;
    let live = true;
    setDraft(emptyDraft());
    setBase(null);
    setLoadError(null);
    setView('pick');
    setQuery('');
    setDescribe('');
    setFound(null);
    setProblem(null);
    setNameProblem(null);
    setSavedId(null);
    setLive([]);
    setReport(null);
    setAdvanced(false);
    setConfirmRemove(false);
    if (mode === 'edit' && scopeId) {
      getScope(scopeId, workspaceRoot)
        .then((s) => {
          if (!live) return;
          setBase(s);
          setDraft(draftOf(s));
          setSavedId(s.id);
        })
        .catch((err) => live && setLoadError(err instanceof Error ? err.message : String(err)));
    }
    return () => {
      live = false;
    };
  }, [open, mode, scopeId, workspaceRoot]);

  // The numbers in the meter need the size of every chosen folder: read the level it sits in.
  const { ensure } = tree;
  useEffect(() => {
    for (const p of [...draft.change, ...draft.read, ...draft.build]) void ensure(parentOf(p));
  }, [draft.change, draft.read, draft.build, ensure]);

  const toggle = (path: string, tier: Tier) => {
    setDraft((d) => ({ ...d, ...toggleTier({ change: d.change, read: d.read }, path, tier) }));
    setReport(null);
    setProblem(null);
  };
  const removePath = (path: string, tier: Tier) => {
    setDraft((d) => ({ ...d, [tier]: d[tier].filter((p) => p !== path) }));
    setReport(null);
  };

  const topFiles = (tree.levels[''] ?? []).filter((n) => !n.is_dir).length;
  const changeFiles = sumTopmost(draft.change, tree.filesOf);
  const readFiles = sumTopmost(draft.read, tree.filesOf);
  const buildFiles = sumTopmost(draft.build, tree.filesOf);
  const everything = sumTopmost([...draft.change, ...draft.read, ...draft.build], tree.filesOf) + topFiles;
  const share = tree.total > 0 ? Math.max(1, Math.round((everything / tree.total) * 100)) : 0;

  const find = async () => {
    if (!describe.trim()) return;
    setFinding(true);
    try {
      const items = await suggestScope(describe, workspaceRoot);
      setFound(items.map((item) => ({ item, choice: item.tier })));
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    } finally {
      setFinding(false);
    }
  };

  const useFound = () => {
    if (!found) return;
    setDraft((d) => {
      let sel = { change: d.change, read: d.read };
      for (const { item, choice } of found) {
        if (choice === 'none') continue;
        if (!sel[choice].includes(item.path)) sel = toggleTier(sel, item.path, choice);
      }
      return { ...d, ...sel, description: d.description || describe.trim() };
    });
    setView('pick');
    setReport(null);
  };

  const writeScope = async (): Promise<{ saved: ScopeView; notes: string[] } | null> => {
    setProblem(null);
    setNameProblem(null);
    if (!draft.name.trim()) {
      setNameProblem('Give the scope a name.');
      nameRef.current?.focus();
      return null;
    }
    if (draft.change.length === 0) {
      setProblem('Choose at least one folder PRISM may change.');
      return null;
    }
    const id = savedId ?? (draft.id || scopeIdFrom(draft.name));
    if (!id) {
      setNameProblem('Use letters or numbers in the name.');
      nameRef.current?.focus();
      return null;
    }
    setSaving(true);
    try {
      const scope = scopeOfDraft({ ...draft, id }, base ?? undefined);
      const { notes } = await saveScope(scope, savedId === null, workspaceRoot);
      setSavedId(id);
      onChanged?.();
      const saved = await getScope(id, workspaceRoot);
      setBase(saved);
      return { saved, notes };
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
      return null;
    } finally {
      setSaving(false);
    }
  };

  const use = async () => {
    const result = await writeScope();
    if (!result) return;
    onUse(result.saved, result.notes);
  };

  const tryIt = async () => {
    const result = await writeScope();
    if (!result) return;
    const saved = result.saved;
    setTrying(true);
    setLive([]);
    setReport(null);
    try {
      const r = await checkScope(saved.id, (e) => setLive((prev) => [...prev, e]), workspaceRoot);
      setReport(r);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    } finally {
      setTrying(false);
    }
  };

  const remove = async () => {
    if (!savedId) return;
    try {
      await removeScope(savedId, workspaceRoot);
      onChanged?.();
      onClose();
    } catch (err) {
      setConfirmRemove(false);
      setProblem(err instanceof Error ? err.message : String(err));
    }
  };

  const chips = (tier: Tier) =>
    draft[tier].length === 0 ? (
      <Typography sx={(t: Theme) => ({ fontSize: '13px', color: t.prism.text.secondary })}>
        {tier === 'change' ? 'Tick “May change” on a folder.' : 'Nothing yet. Tick “Can read” on a folder it depends on.'}
      </Typography>
    ) : (
      <Box sx={{ display: 'flex', gap: 0.75, flexWrap: 'wrap' }}>
        {draft[tier].map((p) => (
          <Chip
            key={p}
            size="small"
            data-testid={`scope-chip-${tier}-${p}`}
            label={
              <Box component="span" sx={(t: Theme) => ({ fontFamily: t.prism.font.mono })}>
                {p}
              </Box>
            }
            onDelete={() => removePath(p, tier)}
            deleteIcon={<CloseIcon aria-label={`Remove ${p}`} />}
            sx={(t: Theme) => ({
              bgcolor: tier === 'change' ? t.prism.status.running.bg : t.prism.status.ok.bg,
              border: `1px solid ${tier === 'change' ? t.prism.status.running.border : t.prism.status.ok.border}`,
              color: tier === 'change' ? t.prism.status.running.fg : t.prism.status.ok.fg,
            })}
          />
        ))}
      </Box>
    );

  const heading = (text: string, id: string) => (
    <Typography id={id} component="h3" sx={{ fontSize: '14px', fontWeight: 700, mb: 0.75 }}>
      {text}
    </Typography>
  );

  const canUse = draft.change.length > 0 && !saving;

  return (
    <Dialog
      open={open}
      onClose={onClose}
      maxWidth={false}
      aria-labelledby="scope-picker-title"
      PaperProps={{
        'data-testid': 'scope-picker',
        sx: { width: 'min(1000px, calc(100vw - 32px))', maxHeight: 'calc(100vh - 32px)', m: 0 },
      } as object}
    >
      <DialogTitle sx={{ display: 'flex', alignItems: 'baseline', gap: 2 }}>
        <Box component="span" id="scope-picker-title" sx={{ flex: 1 }}>
          {mode === 'edit' ? 'Edit scope' : 'Choose a scope'}
        </Box>
        <Typography component="span" data-testid="scope-subline" sx={(t: Theme) => ({ fontSize: '13px', fontWeight: 400, color: t.prism.text.secondary })}>
          {projectName}
          {tree.total > 0 ? ` · ${formatFiles(tree.total)} files` : ''}
        </Typography>
        <IconButton size="small" aria-label="Close" data-testid="scope-close" onClick={onClose}>
          <CloseIcon fontSize="small" />
        </IconButton>
      </DialogTitle>
      <DialogContent sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
        <Typography sx={(t: Theme) => ({ fontSize: '13px', color: t.prism.text.secondary })}>
          A scope is the part of the repository PRISM works in. It plans, reads and changes only that part, so a very large repository stays
          fast and cheap. You can add another scope for a different part at any time.
        </Typography>
        {loadError && <InlineError testId="scope-load-error" words={{ kind: 'unknown', sentence: loadError, suggestion: 'Close this and try again.', details: '' }} />}
        <Box
          sx={{
            display: 'grid',
            gridTemplateColumns: 'minmax(0, 1.15fr) minmax(0, 1fr)',
            gap: 3,
            '@media (max-width: 819.95px)': { gridTemplateColumns: 'minmax(0, 1fr)' },
          }}
        >
          <Box sx={{ minWidth: 0, display: 'flex', flexDirection: 'column', gap: 1.5 }}>
            <ToggleButtonGroup
              exclusive
              size="small"
              value={view}
              aria-label="How to choose folders"
              onChange={(_, v) => v && setView(v)}
              data-testid="scope-view-switch"
            >
              <ToggleButton value="pick" data-testid="scope-view-pick" aria-label="Pick folders" sx={{ textTransform: 'none', px: 2 }}>
                Pick folders
              </ToggleButton>
              <ToggleButton value="describe" data-testid="scope-view-describe" aria-label="Describe it" sx={{ textTransform: 'none', px: 2 }}>
                Describe it
              </ToggleButton>
            </ToggleButtonGroup>

            {view === 'pick' ? (
              <>
                <TextField
                  size="small"
                  label="Search folders"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  inputProps={{ 'data-testid': 'scope-search' }}
                  InputProps={{
                    startAdornment: (
                      <InputAdornment position="start">
                        <SearchIcon fontSize="small" aria-hidden />
                      </InputAdornment>
                    ),
                  }}
                />
                <ScopeTree tree={tree} selection={{ change: draft.change, read: draft.read }} onToggle={toggle} query={query} root={workspaceRoot} />
                <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>
                  Tick <strong>May change</strong> for the part PRISM should work on. Tick <strong>Can read</strong> for code it depends on: agents
                  can look there, but any change to it is refused. Everything else is left out of each ticket's folder.
                </Typography>
              </>
            ) : (
              <Box data-testid="scope-describe" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5 }}>
                <TextField
                  label="Describe the part you want to work on"
                  size="small"
                  multiline
                  minRows={3}
                  placeholder="e.g. The USB serial drivers that make adapters and modems show up as serial ports"
                  value={describe}
                  onChange={(e) => setDescribe(e.target.value)}
                  inputProps={{ 'data-testid': 'scope-describe-text' }}
                />
                <Box>
                  <BusyButton
                    variant="outlined"
                    size="small"
                    busy={finding}
                    busyLabel="Looking…"
                    disabled={!describe.trim()}
                    data-testid="scope-describe-find"
                    onClick={() => void find()}
                  >
                    Find matching folders
                  </BusyButton>
                </Box>
                {found && found.length === 0 && (
                  <Typography data-testid="scope-found-none" sx={{ fontSize: '13px' }}>
                    No folder name matches those words. Try other words, or pick folders from the tree.
                  </Typography>
                )}
                {found && found.length > 0 && (
                  <Box data-testid="scope-found" sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
                    {found.map(({ item, choice }, i) => (
                      <Box
                        key={item.path}
                        data-testid={`scope-found-row-${item.path}`}
                        sx={(t: Theme) => ({
                          display: 'flex',
                          gap: 1.5,
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          flexWrap: 'wrap',
                          p: 1.25,
                          border: `1px solid ${t.prism.border.hairline}`,
                          borderRadius: `${t.prism.radius.card}px`,
                        })}
                      >
                        <Box sx={{ minWidth: 0 }}>
                          <Typography component="code" sx={(t: Theme) => ({ fontFamily: t.prism.font.mono, fontSize: '13px', overflowWrap: 'anywhere' })}>
                            {item.path}
                          </Typography>
                          <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>{item.reason}</Typography>
                        </Box>
                        <ToggleButtonGroup
                          exclusive
                          size="small"
                          value={choice}
                          aria-label={`What to do with ${item.path}`}
                          onChange={(_, v) =>
                            v && setFound((prev) => prev && prev.map((f, j) => (j === i ? { ...f, choice: v } : f)))
                          }
                        >
                          <ToggleButton value="change" data-testid={`scope-found-${item.path}-change`} sx={{ textTransform: 'none', px: 1.5 }}>
                            May change
                          </ToggleButton>
                          <ToggleButton value="read" data-testid={`scope-found-${item.path}-read`} sx={{ textTransform: 'none', px: 1.5 }}>
                            Can read
                          </ToggleButton>
                          <ToggleButton value="none" data-testid={`scope-found-${item.path}-none`} sx={{ textTransform: 'none', px: 1.5 }}>
                            Leave out
                          </ToggleButton>
                        </ToggleButtonGroup>
                      </Box>
                    ))}
                    <Typography data-testid="scope-found-note" sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>
                      Found by matching folder names. No AI was used.
                    </Typography>
                    <Box>
                      <Button variant="contained" size="small" data-testid="scope-found-use" onClick={useFound}>
                        Use these folders
                      </Button>
                    </Box>
                  </Box>
                )}
              </Box>
            )}
          </Box>

          <Box sx={{ minWidth: 0, display: 'flex', flexDirection: 'column', gap: 2 }}>
            <TextField
              inputRef={nameRef}
              size="small"
              label="Name of this scope"
              value={draft.name}
              error={nameProblem !== null}
              helperText={nameProblem ?? undefined}
              onChange={(e) => {
                setDraft((d) => ({ ...d, name: e.target.value }));
                setNameProblem(null);
              }}
              inputProps={{ 'data-testid': 'scope-name', maxLength: 80 }}
            />
            <Box component="section" aria-labelledby="scope-h-change">
              {heading('PRISM may change', 'scope-h-change')}
              {chips('change')}
            </Box>
            <Box component="section" aria-labelledby="scope-h-read">
              {heading('Can read, not change', 'scope-h-read')}
              {chips('read')}
            </Box>
            <Box component="section" aria-labelledby="scope-h-checks">
              {heading('Checks for this scope', 'scope-h-checks')}
              <TextField
                size="small"
                multiline
                minRows={2}
                fullWidth
                hiddenLabel
                placeholder="One command per line, e.g. make M=drivers/usb/serial W=1"
                value={draft.checks}
                onChange={(e) => {
                  setDraft((d) => ({ ...d, checks: e.target.value }));
                  setReport(null);
                }}
                inputProps={{ 'data-testid': 'scope-checks', 'aria-label': 'Checks for this scope', style: { fontFamily: 'monospace', fontSize: '13px' } }}
              />
              <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary, mt: 0.5 })}>
                PRISM runs these after every ticket in this scope, in place of the project-wide checks. <code>{'{base}'}</code> is where the
                ticket started.
              </Typography>
            </Box>

            <Box>
              <Button
                size="small"
                data-testid="scope-advanced-toggle"
                aria-expanded={advanced}
                onClick={() => setAdvanced((v) => !v)}
                endIcon={<ExpandMoreIcon sx={{ transform: advanced ? 'rotate(180deg)' : 'none' }} />}
                sx={{ px: 0.5 }}
              >
                Advanced
              </Button>
              <Collapse in={advanced} unmountOnExit>
                <Box data-testid="scope-advanced" sx={{ display: 'flex', flexDirection: 'column', gap: 1.5, mt: 1 }}>
                  <TextField
                    size="small"
                    multiline
                    minRows={2}
                    label="Set up once for each ticket's folder"
                    value={draft.setup}
                    onChange={(e) => setDraft((d) => ({ ...d, setup: e.target.value }))}
                    inputProps={{ 'data-testid': 'scope-setup' }}
                  />
                  <TextField
                    size="small"
                    multiline
                    minRows={2}
                    label="Full check before a milestone is done"
                    value={draft.milestone}
                    onChange={(e) => setDraft((d) => ({ ...d, milestone: e.target.value }))}
                    inputProps={{ 'data-testid': 'scope-milestone-checks' }}
                  />
                  <TextField
                    size="small"
                    multiline
                    minRows={2}
                    label="Kept so the checks can run"
                    helperText="Folders the checks need but agents do not read, one per line, such as scripts."
                    value={draft.build.join('\n')}
                    onChange={(e) => setDraft((d) => ({ ...d, build: e.target.value.split('\n').map((l) => l.trim()).filter(Boolean) }))}
                    inputProps={{ 'data-testid': 'scope-build' }}
                  />
                  <FormControlLabel
                    control={
                      <Checkbox
                        size="small"
                        checked={draft.full}
                        onChange={(e) => setDraft((d) => ({ ...d, full: e.target.checked }))}
                        inputProps={{ 'data-testid': 'scope-full' } as React.InputHTMLAttributes<HTMLInputElement>}
                      />
                    }
                    label="Copy the whole repository into each ticket's folder"
                  />
                </Box>
              </Collapse>
            </Box>

            <Box
              data-testid="scope-meter"
              sx={(t: Theme) => ({
                p: 1.5,
                border: `1px solid ${t.prism.border.hairline}`,
                borderRadius: `${t.prism.radius.card}px`,
                bgcolor: t.prism.surface.raised,
              })}
            >
              <Typography data-testid="scope-meter-text" sx={{ fontSize: '14px' }}>
                <strong>{formatFiles(everything)}</strong> of {formatFiles(tree.total)} files in each ticket's folder
              </Typography>
              <LinearProgress
                variant="determinate"
                value={Math.min(100, share)}
                aria-label="Share of the repository in each ticket's folder"
                sx={{ my: 1, height: 6, borderRadius: 3 }}
              />
              <Typography data-testid="scope-meter-split" sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>
                {formatFiles(changeFiles)} to change · {formatFiles(readFiles)} to read · {formatFiles(buildFiles + topFiles)} kept so the checks can
                run
              </Typography>
              <Box sx={{ mt: 1 }}>
                <BusyButton
                  size="small"
                  variant="outlined"
                  busy={trying}
                  busyLabel="Checking…"
                  disabled={saving || draft.change.length === 0}
                  data-testid="scope-try"
                  onClick={() => void tryIt()}
                >
                  Check this scope
                </BusyButton>
                <Typography component="span" sx={(t: Theme) => ({ ml: 1.5, fontSize: '12px', color: t.prism.text.secondary })}>
                  Saves it, then runs its checks in a temporary folder with only this scope.
                </Typography>
              </Box>
              {(trying || report || live.length > 0) && <CheckResult live={live} report={report} running={trying} />}
            </Box>
          </Box>
        </Box>
        {problem && (
          <InlineError
            testId="scope-problem"
            words={{ kind: 'unknown', sentence: problem, suggestion: 'Change it, then choose Use this scope again.', details: '' }}
            onDismiss={() => setProblem(null)}
          />
        )}
      </DialogContent>
      <DialogActions sx={{ justifyContent: 'space-between', gap: 1, flexWrap: 'wrap' }}>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.5, minWidth: 0 }}>
          <Typography data-testid="scope-footer-note" sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary })}>
            Choosing a scope changes none of your code in {projectName}.
          </Typography>
          {mode === 'edit' &&
            (confirmRemove ? (
              <Box sx={{ display: 'flex', gap: 1, alignItems: 'center' }}>
                <Typography sx={{ fontSize: '13px' }}>Remove this scope?</Typography>
                <Button size="small" color="error" data-testid="scope-remove-confirm" onClick={() => void remove()}>
                  Remove it
                </Button>
                <Button size="small" onClick={() => setConfirmRemove(false)}>
                  Keep it
                </Button>
              </Box>
            ) : (
              <Button size="small" color="error" data-testid="scope-remove" onClick={() => setConfirmRemove(true)}>
                Remove scope
              </Button>
            ))}
        </Box>
        <Box sx={{ display: 'flex', gap: 1 }}>
          <Button data-testid="scope-cancel" onClick={onClose}>
            Cancel
          </Button>
          <BusyButton variant="contained" busy={saving && !trying} busyLabel="Saving…" disabled={!canUse} data-testid="scope-save" onClick={() => void use()}>
            Use this scope
          </BusyButton>
        </Box>
      </DialogActions>
    </Dialog>
  );
};
