import React from 'react';
import ReactDOM from 'react-dom/client';
import { App } from './App';
import './index.css';

// Browser preview only: `?preview=documents` shows the formatted-text gallery used by the Playwright specs.
const Gallery = React.lazy(() => import('./markdown/Gallery'));
const isGallery = new URLSearchParams(window.location.search).get('preview') === 'documents';

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    {isGallery ? (
      <React.Suspense fallback={null}>
        <Gallery />
      </React.Suspense>
    ) : (
      <App />
    )}
  </React.StrictMode>,
);
