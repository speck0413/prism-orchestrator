{{#if design_kit}}import './theme/tokens.css';
import './theme/base.css';
import { features } from './registry';
import { initTheme } from './theme/tokens';

initTheme();
{{else}}import { features } from './registry';

{{/if}}// Mounts ONE feature alone: /harness.html?feature=<id>
const id = new URLSearchParams(location.search).get('feature');
const view = document.getElementById('view') as HTMLElement;
const feature = features.find((f) => f.id === id);
if (feature) {
  feature.mount(view);
} else {
  view.textContent = `unknown feature: ${id ?? '(none)'}`;
}
