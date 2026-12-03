// Where a project link in rendered text goes. The shell provides the handler that opens a file in the app; any
// <MarkdownView> without its own `onOpenFile` uses it.
import React from 'react';

export type OpenFileHandler = (path: string, fragment: string) => void;

export const OpenFileContext = React.createContext<OpenFileHandler | undefined>(undefined);
