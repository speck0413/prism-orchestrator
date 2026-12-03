// The small cards the Format tab opens at the caret: Link… (text and address) and Picture… (a project file chooser),
// and the question that guards Load again and Open in the code editor. Design spec I8 and M.
import React, { useMemo, useState } from 'react';
import { Box, Button, Popover, TextField, Typography } from '@mui/material';
import type { Theme } from '@mui/material/styles';
import { relativePath, type LinkInfo } from './formatCommands';

export interface Anchor {
  x: number;
  y: number;
}

const card = { p: 3, display: 'flex', flexDirection: 'column', gap: 2.5, width: 340 } as const;

const stopKeys = (e: React.KeyboardEvent, close: () => void, submit?: () => void) => {
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    close();
  } else if (e.key === 'Enter' && submit && !e.shiftKey) {
    e.preventDefault();
    submit();
  }
};

interface LinkPopoverProps {
  anchor: Anchor;
  info: LinkInfo;
  onApply: (text: string, address: string) => void;
  onRemove: () => void;
  onClose: () => void;
}

export const LinkPopover: React.FC<LinkPopoverProps> = ({ anchor, info, onApply, onRemove, onClose }) => {
  const [text, setText] = useState(info.text);
  const [address, setAddress] = useState(info.address);
  const ready = address.trim() !== '';
  const submit = () => ready && onApply(text, address.trim());
  return (
    <Popover
      open
      disableRestoreFocus
      transitionDuration={0}
      onClose={onClose}
      anchorReference="anchorPosition"
      anchorPosition={{ top: anchor.y, left: anchor.x }}
      slotProps={{ paper: { 'data-testid': 'link-popover', role: 'dialog', 'aria-label': 'Link' } as object }}
    >
      <Box sx={card} onKeyDown={(e) => stopKeys(e, onClose, submit)}>
        <TextField
          size="small"
          label="Text"
          value={text}
          onChange={(e) => setText(e.target.value)}
          inputProps={{ 'data-testid': 'link-text' }}
        />
        <TextField
          size="small"
          label="Address"
          autoFocus
          value={address}
          placeholder="https://example.com"
          onChange={(e) => setAddress(e.target.value)}
          inputProps={{ 'data-testid': 'link-address' }}
        />
        <Box sx={{ display: 'flex', gap: 2, justifyContent: 'flex-end' }}>
          {info.existing && (
            <Button size="small" color="inherit" data-testid="link-remove" onClick={onRemove}>
              Remove link
            </Button>
          )}
          <Button size="small" variant="contained" disabled={!ready} data-testid="link-apply" onClick={submit}>
            {info.existing ? 'Update' : 'Add'}
          </Button>
        </Box>
      </Box>
    </Popover>
  );
};

const PICTURE = /\.(png|jpe?g|gif|webp|svg)$/i;

interface PicturePopoverProps {
  anchor: Anchor;
  /** Project-relative paths of every file in the project; the pictures among them are listed. */
  files: string[];
  /** The folder of the document, so the inserted path is relative to it. */
  docDir: string;
  initialAlt: string;
  onInsert: (alt: string, path: string) => void;
  onClose: () => void;
}

export const PicturePopover: React.FC<PicturePopoverProps> = ({ anchor, files, docDir, initialAlt, onInsert, onClose }) => {
  const [alt, setAlt] = useState(initialAlt);
  const [path, setPath] = useState('');
  const pictures = useMemo(() => files.filter((f) => PICTURE.test(f)), [files]);
  const shown = pictures.filter((f) => f.toLowerCase().includes(path.trim().toLowerCase())).slice(0, 8);
  const ready = path.trim() !== '';
  const choose = (f: string) => {
    setPath(relativePath(docDir, f));
    if (alt.trim() === '') setAlt((f.split('/').pop() ?? f).replace(/\.[^.]+$/, ''));
  };
  const submit = () => ready && onInsert(alt.trim(), path.trim());
  return (
    <Popover
      open
      disableRestoreFocus
      transitionDuration={0}
      onClose={onClose}
      anchorReference="anchorPosition"
      anchorPosition={{ top: anchor.y, left: anchor.x }}
      slotProps={{ paper: { 'data-testid': 'picture-popover', role: 'dialog', 'aria-label': 'Picture' } as object }}
    >
      <Box sx={card} onKeyDown={(e) => stopKeys(e, onClose, submit)}>
        <TextField
          size="small"
          label="Picture file"
          autoFocus
          value={path}
          placeholder="Type to search the project, or write a path"
          onChange={(e) => setPath(e.target.value)}
          inputProps={{ 'data-testid': 'picture-path' }}
        />
        <Box
          role="listbox"
          aria-label="Pictures in this project"
          data-testid="picture-list"
          sx={{ display: 'flex', flexDirection: 'column', maxHeight: 160, overflow: 'auto' }}
        >
          {shown.length === 0 ? (
            <Typography sx={(t: Theme) => ({ fontSize: '12px', color: t.prism.text.secondary, py: 1 })}>
              {pictures.length === 0 ? 'This project has no pictures yet.' : 'No picture matches.'}
            </Typography>
          ) : (
            shown.map((f) => (
              <Box
                key={f}
                component="button"
                type="button"
                role="option"
                aria-selected={path === relativePath(docDir, f)}
                data-testid={`picture-option-${f}`}
                onClick={() => choose(f)}
                sx={(t: Theme) => ({
                  textAlign: 'left',
                  fontFamily: t.prism.font.mono,
                  fontSize: '12px',
                  px: 2,
                  py: 1,
                  border: 'none',
                  borderRadius: `${t.prism.radius.control}px`,
                  backgroundColor: 'transparent',
                  color: t.prism.text.primary,
                  cursor: 'pointer',
                  '&:hover, &:focus-visible': { backgroundColor: t.prism.action.hover },
                })}
              >
                {f}
              </Box>
            ))
          )}
        </Box>
        <TextField
          size="small"
          label="Describe the picture"
          value={alt}
          onChange={(e) => setAlt(e.target.value)}
          inputProps={{ 'data-testid': 'picture-alt' }}
        />
        <Box sx={{ display: 'flex', justifyContent: 'flex-end' }}>
          <Button size="small" variant="contained" disabled={!ready} data-testid="picture-insert" onClick={submit}>
            Insert
          </Button>
        </Box>
      </Box>
    </Popover>
  );
};

interface AskProps {
  testId: string;
  message: string;
  confirm: string;
  onConfirm: () => void;
  onCancel: () => void;
}

/** A one-question card at the top of the editor ("Load it again? Unsaved changes will be lost"). */
export const AskCard: React.FC<AskProps> = ({ testId, message, confirm, onConfirm, onCancel }) => (
  <Box
    role="alertdialog"
    aria-label={message}
    data-testid={testId}
    onKeyDown={(e) => stopKeys(e, onCancel)}
    sx={(t: Theme) => ({
      flex: 'none',
      display: 'flex',
      alignItems: 'center',
      gap: 2,
      px: 4,
      py: 1.5,
      backgroundColor: t.prism.status.needsYou.bg,
      borderBottom: `1px solid ${t.prism.status.needsYou.border}`,
      color: t.prism.status.needsYou.fg,
    })}
  >
    <Typography sx={{ fontSize: '13px', flex: 1 }}>{message}</Typography>
    <Button size="small" variant="outlined" color="inherit" data-testid={`${testId}-cancel`} onClick={onCancel}>
      Cancel
    </Button>
    <Button size="small" variant="contained" autoFocus data-testid={`${testId}-confirm`} onClick={onConfirm}>
      {confirm}
    </Button>
  </Box>
);
