import { callFeature } from '../../api';
import type { Feature } from '../../feature';
{{#if design_kit}}import { emptyState } from '../../shell/states';
{{/if}}
export const feature: Feature = {
  id: '{{area.slug}}',
  title: '{{area.lit}}',
  mount(el) {
{{#if design_kit}}    const state = emptyState({
      title: '{{area.lit}}',
      message: 'This area has no screen yet.',
    });
    state.setAttribute('data-testid', 'feature-{{area.slug}}');
    const status = document.createElement('span');
    status.className = 'p-chip';
    status.setAttribute('data-status', 'running');
    status.setAttribute('data-testid', 'status-{{area.slug}}');
    status.textContent = 'checking the backend';
    state.append(status);
    el.append(state);
    const show = (kind: 'ok' | 'error', text: string): void => {
      status.setAttribute('data-status', kind);
      status.textContent = text;
    };
{{else}}    const heading = document.createElement('h1');
    heading.setAttribute('data-testid', 'feature-{{area.slug}}');
    heading.textContent = '{{area.lit}}';
    const status = document.createElement('p');
    status.setAttribute('data-testid', 'status-{{area.slug}}');
    el.append(heading, status);
    const show = (_kind: 'ok' | 'error', text: string): void => {
      status.textContent = text;
    };
{{/if}}    callFeature<{ pong: boolean }>('{{area.slug}}', 'ping')
      .then((answer) => {
        show(answer.pong ? 'ok' : 'error', answer.pong ? 'backend ready' : 'backend not ready');
      })
      .catch((error: unknown) => {
        show('error', `backend error: ${String(error)}`);
      });
  },
};
