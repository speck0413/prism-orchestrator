import React from "react";
import { Box } from "@mui/material";
import CreateNewFolderOutlinedIcon from "@mui/icons-material/CreateNewFolderOutlined";
import ErrorOutlineIcon from "@mui/icons-material/ErrorOutline";
import type { FacetTokens } from "../theme/facetTheme";
import { errorWords } from "../utils/errorWords";
import { STATUS_VAR } from "../theme/tokens";
import { EmptyState } from "./common/EmptyState";
import { DetailsDisclosure } from "./common/InlineError";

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

/** A folder with no project in it yet: the shared empty state with the two ways forward. */
export const EmptyWorkspaceState: React.FC<EmptyProps> = ({ folder, onStartProject, onOpenFolder }) => (
  <EmptyState
    testId="empty-workspace-state"
    icon={<CreateNewFolderOutlinedIcon />}
    title="No project in this folder yet"
    sentence={
      <>
        This folder has no project yet.{" "}
        {folder && (
          <>
            <code data-testid="empty-workspace-folder">{folder}</code>
            <br />
          </>
        )}
        Start a new project here and PRISM will help you plan it, or open a folder that already has one.
      </>
    }
    primary={{ label: "Start a new project here", onClick: onStartProject, testId: "empty-workspace-new-project-btn" }}
    secondary={{ label: "Open another folder", onClick: onOpenFolder, testId: "empty-workspace-open-btn" }}
  />
);

interface ErrorProps {
  tokens: FacetTokens;
  message: string;
  onOpenFolder?: () => void;
  onTryAgain?: () => void;
}

/**
 * A project that could not be opened, in plain words with the technical detail tucked away. It is
 * the same pattern as every inline error: one sentence, one suggested action, closed Details.
 */
export const WorkspaceErrorNotice: React.FC<ErrorProps> = ({ message, onOpenFolder, onTryAgain }) => {
  const words = errorWords(message, "opening the project");
  return (
    <EmptyState
      testId="workspace-error"
      icon={<ErrorOutlineIcon />}
      iconColor={STATUS_VAR.error.fg}
      title="PRISM could not open this project."
      sentence={`${words.sentence} ${words.suggestion}`}
      primary={onOpenFolder ? { label: "Open another folder", onClick: onOpenFolder, testId: "workspace-error-open-folder" } : undefined}
      secondary={onTryAgain ? { label: "Try again", onClick: onTryAgain, testId: "workspace-error-retry" } : undefined}
    >
      <Box sx={{ alignSelf: "stretch" }}>
        <DetailsDisclosure testId="workspace-error" details={words.details} />
      </Box>
    </EmptyState>
  );
};
