import { callFeature } from '../../api';
import type { Feature } from '../../feature';

export const feature: Feature = {
  id: '{{area.slug}}',
  title: '{{area.lit}}',
  mount(el) {
    const heading = document.createElement('h1');
    heading.setAttribute('data-testid', 'feature-{{area.slug}}');
    heading.textContent = '{{area.lit}}';
    const status = document.createElement('p');
    status.setAttribute('data-testid', 'status-{{area.slug}}');
    el.append(heading, status);
    callFeature<{ pong: boolean }>('{{area.slug}}', 'ping')
      .then((answer) => {
        status.textContent = answer.pong ? 'backend ready' : 'backend not ready';
      })
      .catch((error: unknown) => {
        status.textContent = `backend error: ${String(error)}`;
      });
  },
};
