/** One capability of the app. Each lives in its own folder under `features/`. */
export interface Feature {
  /** Stable id, equal to the folder name; used in `data-testid` attributes and URLs. */
  id: string;
  title: string;
  /** Draw the feature into `el`. May return a function that undoes it. */
  mount(el: HTMLElement): void | (() => void);
}
