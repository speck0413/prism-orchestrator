import React, { useEffect, useState } from 'react';
import {
  Button,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  MenuItem,
  TextField,
} from '@mui/material';
import type { Ticket } from '../../types/prism';
import { MarkdownField } from '../../markdown/MarkdownField';

export interface NoteDialogRequest {
  kind: 'planner-note' | 'send-back';
  /** Pre-selected ticket (the ticket tab) or the one being sent back. */
  ticketId?: string;
}

interface NoteDialogProps {
  request: NoteDialogRequest | null;
  tickets: Ticket[];
  onClose: () => void;
  /** Resolves when done; a rejection is shown in the dialog. */
  onSubmit: (request: NoteDialogRequest, ticketId: string, note: string) => Promise<void> | void;
}

/** One small dialog for the two commands that need a sentence from the person. */
export const NoteDialog: React.FC<NoteDialogProps> = ({ request, tickets, onClose, onSubmit }) => {
  const [ticketId, setTicketId] = useState('');
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const open = request !== null;

  useEffect(() => {
    if (!request) return;
    setTicketId(request.ticketId ?? tickets[0]?.id ?? '');
    setNote('');
    setError(null);
  }, [request, tickets]);

  const sendBack = request?.kind === 'send-back';
  const submit = async () => {
    if (!request || !ticketId || !note.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await onSubmit(request, ticketId, note.trim());
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onClose={() => !busy && onClose()} maxWidth="sm" fullWidth>
      <DialogTitle>{sendBack ? 'Send back for changes' : 'Add a note for the planner'}</DialogTitle>
      <DialogContent sx={{ display: 'flex', flexDirection: 'column', gap: 3 }} data-testid="ribbon-note-dialog">
        {!sendBack && (
          <TextField
            select
            size="small"
            label="Ticket"
            value={ticketId}
            onChange={(e) => setTicketId(e.target.value)}
            inputProps={{ 'data-testid': 'ribbon-note-ticket' }}
            sx={{ mt: 1 }}
          >
            {tickets.map((t) => (
              <MenuItem key={t.id} value={t.id}>
                {t.id}: {t.title}
              </MenuItem>
            ))}
          </TextField>
        )}
        <MarkdownField
          autoFocus
          label={sendBack ? 'What should change?' : 'Your note'}
          value={note}
          onChange={setNote}
          onSubmit={() => {
            if (!busy && note.trim() && ticketId) void submit();
          }}
          testId="ribbon-note-input"
          error={Boolean(error)}
          helperText={error ?? (sendBack ? 'The agent reads this before it tries again.' : 'The planner reads it on its next pass.')}
        />
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose} disabled={busy}>
          Cancel
        </Button>
        <Button
          variant="contained"
          data-testid="ribbon-note-submit"
          disabled={busy || !note.trim() || !ticketId}
          onClick={() => void submit()}
        >
          {sendBack ? 'Send back' : 'Add note'}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
