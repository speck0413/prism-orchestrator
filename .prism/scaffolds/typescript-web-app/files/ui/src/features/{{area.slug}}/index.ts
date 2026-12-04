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
    el.append(state);
{{else}}    const heading = document.createElement('h1');
    heading.setAttribute('data-testid', 'feature-{{area.slug}}');
    heading.textContent = '{{area.lit}}';
    el.append(heading);
{{/if}}  },
};
