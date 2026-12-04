import React, { useEffect, useRef, useState } from 'react';
import {
  Alert,
  Box,
  Button,
  Checkbox,
  FormControlLabel,
  LinearProgress,
  List,
  ListItemButton,
  TextField,
  Typography,
} from '@mui/material';
import type { FacetTokens } from '../theme/facetTheme';
import type { CloneErrorKind, CloneProgressEvent, GhRepo, GhStatus, RepoUrlInfo } from '../types/prism';
import {
  CloneFailure,
  cancelClone,
  cloneRepository,
  defaultProjectsFolder,
  ghStatus,
  inspectFolder,
  listGithubRepos,
  validateRepoUrl,
} from '../api/prismClient';
import { canPickFolder, pickFolder } from '../api/folderPicker';
import { BusyButton } from './BusyButton';

export interface GithubStartPanelProps {
  tokens: FacetTokens;
  /** The copy is a PRISM project: open it as it is. */
  onOpenExisting: (path: string) => void;
  /** The copy is not a PRISM project: carry on with the import flow on it. */
  onImport: (path: string) => void;
  /** The wizard's footer button starts the copy: the panel keeps its own button out of sight. */
  submitRef?: React.MutableRefObject<(() => void) | null>;
  onState?: (state: { canClone: boolean; cloning: boolean }) => void;
}

/** The sentence shown for each way a copy can fail. */
export function cloneErrorText(kind: CloneErrorKind, message: string, dest: string): string {
  switch (kind) {
    case 'auth_failed':
      return 'Sign in to GitHub first: run `gh auth login`, or set up git credentials.';
    case 'not_found':
      return 'That repository was not found. Check the address, and that you can see it on GitHub.';
    case 'network':
      return 'Could not reach GitHub. Check your internet connection and try again.';
    case 'destination_not_empty':
      return `${dest} already has files in it. Choose another folder name or folder.`;
    case 'cancelled':
      return 'The copy was cancelled. Nothing was kept.';
    default:
      return message;
  }
}

/** `gh repo list` reports the size in kilobytes: 500 MB. */
const BIG_REPOSITORY_KB = 500 * 1024;

function joinPath(parent: string, name: string): string {
  return `${parent.replace(/[\\/]+$/, '')}/${name}`;
}

export const GithubStartPanel: React.FC<GithubStartPanelProps> = ({
  tokens,
  onOpenExisting,
  onImport,
  submitRef,
  onState,
}) => {
  const [url, setUrl] = useState('');
  const [repo, setRepo] = useState<RepoUrlInfo | null>(null);
  const [urlProblem, setUrlProblem] = useState<string | null>(null);
  const [gh, setGh] = useState<GhStatus | null>(null);
  const [listOpen, setListOpen] = useState(false);
  const [repos, setRepos] = useState<GhRepo[] | null>(null);
  const [reposError, setReposError] = useState<string | null>(null);
  const [search, setSearch] = useState('');
  const [parent, setParent] = useState('');
  const [name, setName] = useState('');
  const [nameTouched, setNameTouched] = useState(false);
  const [cloning, setCloning] = useState(false);
  const [progress, setProgress] = useState<CloneProgressEvent | null>(null);
  const [failure, setFailure] = useState<{ kind: CloneErrorKind; text: string } | null>(null);
  const [pickError, setPickError] = useState<string | null>(null);
  // "It is very large: copy only what is needed" (the history and the file list now, the files later).
  const [partial, setPartial] = useState(false);
  const [partialTouched, setPartialTouched] = useState(false);
  const alive = useRef(true);
  const cloningRef = useRef(false);
  cloningRef.current = cloning;
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      // Closing the wizard mid-copy stops the copy.
      if (cloningRef.current) void cancelClone();
    };
  }, []);

  useEffect(() => {
    void ghStatus()
      .then((s) => alive.current && setGh(s))
      .catch(() => alive.current && setGh({ installed: false, signed_in: false }));
    void defaultProjectsFolder()
      .then((p) => alive.current && setParent((cur) => cur || p))
      .catch(() => undefined);
  }, []);

  // Live check of the address, a moment after typing stops.
  useEffect(() => {
    const text = url.trim();
    if (!text) {
      setRepo(null);
      setUrlProblem(null);
      return;
    }
    let current = true;
    const timer = window.setTimeout(() => {
      validateRepoUrl(text)
        .then((r) => {
          if (!current) return;
          setRepo(r);
          setUrlProblem(null);
        })
        .catch((err) => {
          if (!current) return;
          setRepo(null);
          setUrlProblem(err instanceof Error ? err.message : String(err));
        });
    }, 150);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [url]);

  useEffect(() => {
    if (repo && !nameTouched) setName(repo.folder_name);
  }, [repo, nameTouched]);

  // A repository GitHub reports as over 500 MB starts with the box ticked; the person can untick it.
  useEffect(() => {
    if (!repo || partialTouched) return;
    const size = (repos ?? []).find((r) => r.url === repo.url)?.diskUsage ?? 0;
    setPartial(size > BIG_REPOSITORY_KB);
  }, [repo, repos, partialTouched]);

  const openList = async () => {
    const next = !listOpen;
    setListOpen(next);
    if (next && repos === null) {
      setReposError(null);
      try {
        const found = await listGithubRepos();
        if (alive.current) setRepos(found);
      } catch (err) {
        if (alive.current) {
          setRepos([]);
          setReposError(err instanceof Error ? err.message : String(err));
        }
      }
    }
  };

  const chooseParent = async () => {
    setPickError(null);
    try {
      const picked = await pickFolder({
        title: 'Choose the folder to put the repository in',
        defaultPath: parent || undefined,
      });
      if (picked) setParent(picked);
    } catch (err) {
      setPickError(err instanceof Error ? err.message : String(err));
    }
  };

  const dest = parent.trim() && name.trim() ? joinPath(parent.trim(), name.trim()) : '';
  const canClone = Boolean(repo) && Boolean(dest) && !cloning;

  const startClone = async () => {
    if (!repo || !dest) return;
    setCloning(true);
    setFailure(null);
    setProgress({ phase: 'Starting', percent: null });
    try {
      const done = await cloneRepository(repo.url, parent.trim(), name.trim(), (p) => {
        if (alive.current) setProgress(p);
      }, partial);
      const found = await inspectFolder(done.path);
      if (!alive.current) return;
      if (found.format_problem) {
        setFailure({ kind: 'other', text: found.format_problem });
      } else if (found.is_prism_project) onOpenExisting(done.path);
      else onImport(done.path);
    } catch (err) {
      if (!alive.current) return;
      const f = err instanceof CloneFailure ? err : new CloneFailure('other', String(err));
      setFailure({ kind: f.kind, text: cloneErrorText(f.kind, f.message, dest) });
    } finally {
      if (alive.current) {
        setCloning(false);
        setProgress(null);
      }
    }
  };

  if (submitRef) submitRef.current = () => void startClone();
  useEffect(() => {
    onState?.({ canClone, cloning });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [canClone, cloning]);

  const shown = (repos ?? []).filter((r) => {
    const q = search.trim().toLowerCase();
    return !q || r.nameWithOwner.toLowerCase().includes(q) || (r.description ?? '').toLowerCase().includes(q);
  });

  return (
    <Box data-testid="github-start-panel" sx={{ display: 'flex', flexDirection: 'column', gap: 2 }}>
      <Typography sx={{ fontSize: '13px', color: tokens.textMuted }}>
        PRISM copies the repository to this computer, then reads it. If it already is a PRISM
        project, it opens with everything it knew: the plan, the steps and what is done. Your
        GitHub sign-in is the one your own git or GitHub tool already has; PRISM never asks for a
        password or token.
      </Typography>

      <Box>
        <TextField
          label="Repository address"
          size="small"
          fullWidth
          placeholder="https://github.com/owner/repository"
          value={url}
          disabled={cloning}
          onChange={(e) => {
            setUrl(e.target.value);
            setNameTouched(false);
            setFailure(null);
          }}
          error={Boolean(urlProblem)}
          InputLabelProps={{ shrink: true }}
          inputProps={{ 'data-testid': 'github-url' }}
        />
        <Box sx={{ minHeight: 20, mt: 0.5 }}>
          {repo && (
            <Typography data-testid="github-repo-name" sx={{ fontSize: '13px', color: tokens.textPrimary }}>
              Repository: <strong>{repo.display_name}</strong>
            </Typography>
          )}
          {urlProblem && (
            <Typography data-testid="github-url-problem" sx={{ fontSize: '12px', color: tokens.errorText }}>
              {urlProblem}
            </Typography>
          )}
        </Box>
      </Box>

      {gh?.signed_in ? (
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1 }}>
          <Box>
            <Button
              size="small"
              variant="outlined"
              data-testid="github-pick-btn"
              disabled={cloning}
              onClick={() => void openList()}
            >
              {listOpen ? 'Hide my repositories' : 'Pick from my repositories'}
            </Button>
          </Box>
          {listOpen && (
            <Box
              data-testid="github-repo-list"
              sx={{ border: `1px solid ${tokens.border}`, borderRadius: '3px', p: 1 }}
            >
              <TextField
                size="small"
                fullWidth
                placeholder="Search your repositories"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                inputProps={{ 'data-testid': 'github-repo-search', 'aria-label': 'Search your repositories' }}
              />
              {repos === null && (
                <Typography data-testid="github-repo-loading" sx={{ fontSize: '13px', color: tokens.textMuted, p: 1 }}>
                  Loading your repositories…
                </Typography>
              )}
              {reposError && (
                <Alert severity="error" data-testid="github-repo-error" sx={{ mt: 1, py: 0.5, fontSize: '13px' }}>
                  {reposError}
                </Alert>
              )}
              {repos !== null && !reposError && shown.length === 0 && (
                <Typography data-testid="github-repo-empty" sx={{ fontSize: '13px', color: tokens.textMuted, p: 1 }}>
                  No repositories match.
                </Typography>
              )}
              <List dense sx={{ maxHeight: 220, overflowY: 'auto', p: 0, mt: 0.5 }}>
                {shown.map((r) => (
                  <ListItemButton
                    key={r.nameWithOwner}
                    data-testid="github-repo-row"
                    onClick={() => {
                      setUrl(r.url);
                      setNameTouched(false);
                      setFailure(null);
                      setListOpen(false);
                    }}
                    sx={{ display: 'block' }}
                  >
                    <Typography sx={{ fontSize: '13px', fontWeight: 600 }}>
                      {r.nameWithOwner}
                      {r.isPrivate ? ' · private' : ''}
                    </Typography>
                    {r.description && (
                      <Typography sx={{ fontSize: '12px', color: tokens.textMuted }}>{r.description}</Typography>
                    )}
                  </ListItemButton>
                ))}
              </List>
            </Box>
          )}
        </Box>
      ) : (
        gh && (
          <Typography data-testid="github-gh-hint" sx={{ fontSize: '12px', color: tokens.textMuted }}>
            {gh.installed
              ? 'To pick from your own repositories, sign in with the GitHub tool: run `gh auth login`, then reopen this.'
              : 'To pick from your own repositories, install the GitHub tool (gh) and run `gh auth login`. You can always paste an address above.'}
          </Typography>
        )
      )}

      <Box sx={{ display: 'flex', gap: 1, alignItems: 'flex-start' }}>
        <TextField
          label="Put it in this folder"
          size="small"
          fullWidth
          value={parent}
          disabled={cloning}
          onChange={(e) => setParent(e.target.value)}
          InputLabelProps={{ shrink: true }}
          inputProps={{ 'data-testid': 'github-parent' }}
        />
        {canPickFolder() && (
          <Button
            size="small"
            variant="outlined"
            data-testid="github-choose-parent"
            disabled={cloning}
            onClick={() => void chooseParent()}
            sx={{ height: 40, flexShrink: 0 }}
          >
            Choose folder…
          </Button>
        )}
      </Box>
      {pickError && (
        <Alert severity="error" sx={{ py: 0.5, fontSize: '13px' }}>
          {pickError}
        </Alert>
      )}
      <TextField
        label="Folder name"
        size="small"
        fullWidth
        value={name}
        disabled={cloning}
        onChange={(e) => {
          setName(e.target.value);
          setNameTouched(true);
        }}
        InputLabelProps={{ shrink: true }}
        helperText={dest ? `It will be copied to ${dest}` : undefined}
        inputProps={{ 'data-testid': 'github-folder-name' }}
      />

      <Box>
        <FormControlLabel
          control={
            <Checkbox
              size="small"
              checked={partial}
              disabled={cloning}
              onChange={(e) => {
                setPartial(e.target.checked);
                setPartialTouched(true);
              }}
              inputProps={{ 'data-testid': 'github-partial' } as React.InputHTMLAttributes<HTMLInputElement>}
            />
          }
          label="It is very large: copy only what is needed"
        />
        <Typography data-testid="github-partial-help" sx={{ fontSize: '12px', color: tokens.textMuted, ml: 4 }}>
          PRISM copies the history and the list of files now, and the files themselves only for the part you choose.
        </Typography>
      </Box>

      {cloning && (
        <Box data-testid="github-progress" sx={{ display: 'flex', flexDirection: 'column', gap: 0.5 }}>
          <LinearProgress
            variant={progress?.percent != null ? 'determinate' : 'indeterminate'}
            value={progress?.percent ?? 0}
            aria-label="Copying the repository"
          />
          <Typography data-testid="github-progress-text" sx={{ fontSize: '12px', color: tokens.textMuted }}>
            {progress?.phase ?? 'Starting'}
            {progress?.percent != null ? ` ${progress.percent}%` : '…'}
          </Typography>
        </Box>
      )}

      {failure && (
        <Alert
          severity={failure.kind === 'cancelled' ? 'info' : 'error'}
          data-testid="github-error"
          data-kind={failure.kind}
          sx={{ py: 0.5, fontSize: '13px' }}
        >
          {failure.text}
        </Alert>
      )}

      <Box sx={{ display: 'flex', gap: 1 }}>
        {!submitRef && <BusyButton
          size="small"
          variant="contained"
          data-testid="github-clone-btn"
          busy={cloning}
          busyLabel="Copying…"
          disabled={!canClone}
          onClick={() => void startClone()}
        >
          Copy it and continue
        </BusyButton>}
        {cloning && (
          <Button size="small" data-testid="github-cancel-btn" onClick={() => void cancelClone()}>
            Cancel
          </Button>
        )}
      </Box>
    </Box>
  );
};
