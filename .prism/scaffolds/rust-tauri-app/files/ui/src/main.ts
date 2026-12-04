{{#if design_kit}}import './theme/tokens.css';
import './theme/base.css';
{{/if}}import { features } from './registry';
{{#if design_kit}}import { initTheme } from './theme/tokens';

initTheme();
{{/if}}
const nav = document.getElementById('nav') as HTMLElement;
const view = document.getElementById('view') as HTMLElement;
let unmount: void | (() => void);

function show(id: string): void {
  const feature = features.find((f) => f.id === id);
  if (!feature) return;
  if (typeof unmount === 'function') unmount();
  view.replaceChildren();
  unmount = feature.mount(view);
  for (const button of nav.querySelectorAll('button')) {
    button.setAttribute('aria-pressed', String(button.dataset.feature === id));
  }
}

for (const feature of features) {
  const button = document.createElement('button');
  button.textContent = feature.title;
  button.dataset.feature = feature.id;
  button.dataset.testid = `nav-${feature.id}`;
  button.setAttribute('data-testid', `nav-${feature.id}`);
  button.addEventListener('click', () => show(feature.id));
  nav.append(button);
}
if (features.length > 0) show(features[0].id);
