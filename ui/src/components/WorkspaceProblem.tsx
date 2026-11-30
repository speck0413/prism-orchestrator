import React, { useState } from "react";
import { Box, Button, Collapse, Typography } from "@mui/material";
import type { FacetTokens } from "../theme/facetTheme";

/** The folder a "could not read ticket DAG" message is about, if the message names one. */
export function folderFromDagError(message: string): string | null {
  const m = message.match(/'(.*?)[\\/]\.prism[\\/]tickets-dag\.json'/);
  return m ? m[1] : null;
}

/** True when the folder simply has no PRISM project yet (the ticket DAG file does not exist). */
export function isMissingProjectError(message: string): boolean {
  return (
    /tickets-dag\.json/.test(message) &&
    /No such file or directory|os error 2|\(os error 3\)|cannot find the (file|path)/i.test(
      message,
    )
  );
}

interface EmptyProps {
  tokens: FacetTokens;
  folder: string | null;
  onStartProject: () => void;
  onOpenFolder: () => void;
}

export const EmptyWorkspaceState: React.FC<EmptyProps> = ({
  tokens,
  folder,
  onStartProject,
  onOpenFolder,
}) => (
  <Box
    data-testid="empty-workspace-state"
    sx={{
      flex: 1,
      display: "flex",
      flexDirection: "column",
      alignItems: "center",
      justifyContent: "center",
      gap: 2,
      p: 4,
      textAlign: "center",
    }}
  >
    <Typography sx={{ fontSize: "20px", fontWeight: 600 }}>
      No project in this folder yet
    </Typography>
    <Typography
      sx={{ fontSize: "14px", color: tokens.textMuted, maxWidth: 520 }}
    >
      This folder has no project yet.{" "}
      {folder && (
        <>
          <code data-testid="empty-workspace-folder">{folder}</code>
          <br />
        </>
      )}
      Start a new project here and PRISM will help you plan it, or open a folder
      that already has one.
    </Typography>
    <Box sx={{ display: "flex", gap: 2, mt: 1 }}>
      <Button
        variant="contained"
        data-testid="empty-workspace-new-project-btn"
        onClick={onStartProject}
        sx={{ fontSize: "14px", px: 3, py: 1 }}
      >
        Start a new project here
      </Button>
      <Button
        variant="outlined"
        data-testid="empty-workspace-open-btn"
        onClick={onOpenFolder}
        sx={{ fontSize: "14px", px: 3, py: 1 }}
      >
        Open another folder
      </Button>
    </Box>
  </Box>
);

interface ErrorProps {
  tokens: FacetTokens;
  message: string;
}

/** A real problem, in plain words, with the technical detail tucked away. */
export const WorkspaceErrorNotice: React.FC<ErrorProps> = ({
  tokens,
  message,
}) => {
  const [showDetails, setShowDetails] = useState(false);
  return (
    <Box data-testid="workspace-error" sx={{ p: 3 }}>
      <Typography color="error" sx={{ fontSize: "14px", fontWeight: 600 }}>
        PRISM could not open this project.
      </Typography>
      <Typography sx={{ fontSize: "13px", color: tokens.textMuted, mt: 0.5 }}>
        Something in the project&apos;s files looks damaged or unreadable.
        Nothing was changed. You can open another folder, or share the details
        below with whoever set the project up.
      </Typography>
      <Button
        size="small"
        data-testid="workspace-error-details-toggle"
        aria-expanded={showDetails}
        onClick={() => setShowDetails((v) => !v)}
        sx={{ mt: 1, px: 0 }}
      >
        {showDetails ? "Hide details" : "Details"}
      </Button>
      <Collapse in={showDetails} unmountOnExit>
        <Box
          component="pre"
          data-testid="workspace-error-details"
          sx={{
            m: 0,
            mt: 0.5,
            p: 1.5,
            fontSize: "12px",
            whiteSpace: "pre-wrap",
            wordBreak: "break-word",
            border: `1px solid ${tokens.border}`,
            bgcolor: tokens.panelBg,
          }}
        >
          {message}
        </Box>
      </Collapse>
    </Box>
  );
};
