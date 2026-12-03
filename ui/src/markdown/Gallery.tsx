// Preview only (`?preview=documents&fixture=all|broken|hostile|plain&theme=light|dark`): renders one fixture
// document with the real renderer. Used by the Playwright specs; the desktop app never opens it.
import React from 'react';
import { Button, CssBaseline, ThemeProvider } from '@mui/material';
import { createFacetTheme } from '../theme/facetTheme';
import { FIXTURES } from './fixtures';
import { MarkdownView } from './MarkdownView';

export const Gallery: React.FC = () => {
  const params = new URLSearchParams(window.location.search);
  const [mode, setMode] = React.useState<'light' | 'dark'>(params.get('theme') === 'light' ? 'light' : 'dark');
  const theme = React.useMemo(() => createFacetTheme(mode), [mode]);
  const source = FIXTURES[params.get('fixture') ?? 'all'] ?? FIXTURES.all;
  return (
    <ThemeProvider theme={theme}>
      <CssBaseline />
      <div style={{ maxWidth: 760, margin: '0 auto', padding: 24 }} data-testid="gallery" data-theme-mode={mode}>
        <Button data-testid="gallery-theme" onClick={() => setMode(mode === 'dark' ? 'light' : 'dark')}>
          Switch theme
        </Button>
        <MarkdownView source={source} baseDir="docs" />
      </div>
    </ThemeProvider>
  );
};

export default Gallery;
