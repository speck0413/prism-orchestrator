import type { Feature } from '../../feature';

export const feature: Feature = {
  id: '{{area.slug}}',
  title: '{{area.lit}}',
  mount(el) {
    const heading = document.createElement('h1');
    heading.setAttribute('data-testid', 'feature-{{area.slug}}');
    heading.textContent = '{{area.lit}}';
    el.append(heading);
  },
};
