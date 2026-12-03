import React from 'react';
import { Divider, ListItemIcon, ListItemText, Menu, MenuItem } from '@mui/material';
import OpenInFullIcon from '@mui/icons-material/OpenInFull';
import NoteAddOutlinedIcon from '@mui/icons-material/NoteAddOutlined';
import MemoryOutlinedIcon from '@mui/icons-material/MemoryOutlined';
import ForumOutlinedIcon from '@mui/icons-material/ForumOutlined';
import SendOutlinedIcon from '@mui/icons-material/SendOutlined';

export interface CardMenuTarget {
  ticketId: string;
  /** The "…" button (or the card) to return focus to; null for a right-click. */
  anchor: HTMLElement | null;
  at?: { x: number; y: number };
}

interface CardMenuProps {
  target: CardMenuTarget | null;
  onClose: () => void;
  onOpenDetails: (ticketId: string) => void;
  onAddNote: (ticketId: string) => void;
  /** Absent in the browser preview: the model cannot be changed there. */
  onChangeModel?: (ticketId: string) => void;
  onShowInActivity?: (ticketId: string) => void;
  /** Notes waiting to be sent to the planner; a "Send notes" row appears when above zero. */
  queuedNotes: number;
  onSendNotes?: () => void;
}

/** The ticket's actions: the "…" button, right-click and Shift+F10 all open this one menu. */
export const CardMenu: React.FC<CardMenuProps> = ({
  target,
  onClose,
  onOpenDetails,
  onAddNote,
  onChangeModel,
  onShowInActivity,
  queuedNotes,
  onSendNotes,
}) => {
  const id = target?.ticketId ?? '';
  const run = (fn: () => void) => () => {
    onClose();
    fn();
  };
  const useAnchor = target?.anchor != null;
  return (
    <Menu
      open={target !== null}
      onClose={onClose}
      anchorEl={useAnchor ? target?.anchor : undefined}
      anchorReference={useAnchor ? 'anchorEl' : 'anchorPosition'}
      anchorPosition={!useAnchor && target?.at ? { top: target.at.y, left: target.at.x } : undefined}
      data-testid="card-menu"
      slotProps={{ paper: { sx: { minWidth: 220 } }, list: { dense: true, 'aria-label': `Actions for ${id}` } }}
    >
      <MenuItem data-testid="card-menu-details" onClick={run(() => onOpenDetails(id))}>
        <ListItemIcon>
          <OpenInFullIcon fontSize="small" />
        </ListItemIcon>
        <ListItemText>Open details</ListItemText>
      </MenuItem>
      <MenuItem data-testid="kanban-context-queue-feedback" onClick={run(() => onAddNote(id))}>
        <ListItemIcon>
          <NoteAddOutlinedIcon fontSize="small" />
        </ListItemIcon>
        <ListItemText>Add a note for the planner…</ListItemText>
      </MenuItem>
      {onChangeModel && (
        <MenuItem data-testid="card-menu-model" onClick={run(() => onChangeModel(id))}>
          <ListItemIcon>
            <MemoryOutlinedIcon fontSize="small" />
          </ListItemIcon>
          <ListItemText>Change who builds it…</ListItemText>
        </MenuItem>
      )}
      {onShowInActivity && (
        <MenuItem data-testid="card-menu-activity" onClick={run(() => onShowInActivity(id))}>
          <ListItemIcon>
            <ForumOutlinedIcon fontSize="small" />
          </ListItemIcon>
          <ListItemText>Show in Activity</ListItemText>
        </MenuItem>
      )}
      {onSendNotes && queuedNotes > 0 && <Divider />}
      {onSendNotes && queuedNotes > 0 && (
        <MenuItem data-testid="card-menu-send-notes" onClick={run(onSendNotes)}>
          <ListItemIcon>
            <SendOutlinedIcon fontSize="small" />
          </ListItemIcon>
          <ListItemText>{`Send notes (${queuedNotes})`}</ListItemText>
        </MenuItem>
      )}
    </Menu>
  );
};
