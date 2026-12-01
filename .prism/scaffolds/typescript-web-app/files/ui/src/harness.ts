import { features } from './registry';

// Mounts ONE feature alone: /harness.html?feature=<id>
const id = new URLSearchParams(location.search).get('feature');
const view = document.getElementById('view') as HTMLElement;
const feature = features.find((f) => f.id === id);
if (feature) {
  feature.mount(view);
} else {
  view.textContent = `unknown feature: ${id ?? '(none)'}`;
}
