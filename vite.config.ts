import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import path from 'node:path';

/**
 * Mermaid's optional ELK layout engine pulls in elkjs (about 1.5 MB, EPL-2.0). PRISM draws with the default
 * dagre layout only, so the ELK chunk is replaced by a stub and elkjs never reaches the bundle.
 */
function withoutElk(): Plugin {
  const stub = '\0prism-elk-stub';
  return {
    name: 'prism-without-elk',
    enforce: 'pre',
    resolveId(source, importer) {
      if (importer && /node_modules[\\/]mermaid[\\/]/.test(importer) && /(^|\/)elk-[A-Za-z0-9_-]+\.mjs$/.test(source)) return stub;
      if (source === 'elkjs' || source.startsWith('elkjs/')) return stub;
      return null;
    },
    load(id) {
      if (id !== stub) return null;
      return "export const render = async () => { throw new Error('The ELK layout is not available in PRISM'); };\nexport default {};";
    },
  };
}

export default defineConfig({
  base: './',
  plugins: [withoutElk(), react()],
  server: {
    port: 1420,
    strictPort: true,
    fs: {
      allow: [path.resolve(__dirname, '.')],
    },
  },
  preview: {
    port: 1420,
    strictPort: true,
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    chunkSizeWarningLimit: 5000,
    rollupOptions: {
      output: {
        // A function, not a list: with a list, Vite's preload helper is pulled into the Monaco chunk and the
        // 4 MB editor is fetched at start-up even though it only opens for non-markdown files.
        manualChunks(id: string) {
          if (id.includes('vite/preload-helper') || id.includes('commonjsHelpers')) return 'helpers';
          if (/node_modules[\\/](monaco-editor|@monaco-editor)[\\/]/.test(id)) return 'monaco';
          if (/node_modules[\\/]@mui[\\/](material|icons-material)[\\/]/.test(id)) return 'mui';
          return undefined;
        },
      },
    },
  },
});
