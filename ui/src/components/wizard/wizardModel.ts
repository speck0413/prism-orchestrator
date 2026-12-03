// The new-project wizard's steps: which come in what order for each way of starting, and what
// each is called.
import type { WizardDraft } from '../../types/prism';

export type WizardSource = 'new' | 'import' | 'github';
export type StepKey = 'start' | 'describe' | 'repo' | 'found' | 'setup' | 'planning' | 'review';

export const WIZARD_PATHS: Record<WizardSource, StepKey[]> = {
  new: ['start', 'describe', 'setup', 'planning', 'review'],
  import: ['start', 'found', 'setup', 'planning', 'review'],
  github: ['start', 'repo', 'found', 'setup', 'planning', 'review'],
};

export const STEP_NAMES: Record<StepKey, string> = {
  start: 'Start',
  describe: 'Describe it',
  repo: 'Get the repository',
  found: 'What to do next',
  setup: "How it's built",
  planning: 'Planning',
  review: 'Review the plan',
};

/** The words on the footer's one primary button, per step. */
export const PRIMARY_WORDS: Record<StepKey, string> = {
  start: 'Continue',
  describe: 'Continue',
  repo: 'Copy it and continue',
  found: 'Continue',
  setup: 'Write the plan',
  planning: 'Review the plan',
  review: 'Create and start building',
};

/** The steps that hold what the person typed (a "Sharper wording" check runs when they continue). */
export function isAnswersStep(key: StepKey): boolean {
  return key === 'describe' || key === 'found';
}

/** A draft step that has nothing to restore into (the plan is not kept) resumes one step earlier. */
export function resumeKey(source: WizardSource, key: string): StepKey {
  const steps = WIZARD_PATHS[source];
  const found = steps.find((s) => s === key);
  if (!found || found === 'planning' || found === 'review') return 'setup';
  return found;
}

export type DraftAnswers = Omit<WizardDraft, 'version' | 'updated_at'>;

export function makeDraft(answers: DraftAnswers): WizardDraft {
  return { version: 1, updated_at: new Date().toISOString(), ...answers };
}
