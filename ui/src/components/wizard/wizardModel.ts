// The new-project wizard's steps: which come in what order for each way of starting, and what
// each is called.
import type { GeneratedProjectPlan, WizardDraft } from '../../types/prism';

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

/** Where a kept draft resumes: the review when its finished plan was kept too, else one step before Planning. */
export function resumeKey(source: WizardSource, key: string, hasPlan = false): StepKey {
  const steps = WIZARD_PATHS[source];
  const found = steps.find((s) => s === key);
  if (found === 'review' && hasPlan) return 'review';
  if (!found || found === 'planning' || found === 'review') return 'setup';
  return found;
}

/** The finished plan the wizard keeps next to its draft, with what the person decided about it. */
export interface SavedWizardPlan {
  version: 1;
  /** The planning request the plan answers; a different request plans again. */
  key: string;
  plan: GeneratedProjectPlan;
  cap_choice: 'suggested' | 'other' | 'none';
  cap_amount: string;
  /** The change of technology that was planned in, if any. */
  stack_change: string;
  /** The checks and answers of "Tighten the plan" are already in the plan. */
  suggestions_applied: boolean;
}

export function isSavedPlan(value: unknown): value is SavedWizardPlan {
  const v = value as Partial<SavedWizardPlan> | null;
  return (
    !!v &&
    v.version === 1 &&
    typeof v.key === 'string' &&
    !!v.plan &&
    typeof v.plan === 'object' &&
    !!(v.plan as GeneratedProjectPlan).dag &&
    Array.isArray((v.plan as GeneratedProjectPlan).dag.tickets)
  );
}

export type DraftAnswers = Omit<WizardDraft, 'version' | 'updated_at'>;

export function makeDraft(answers: DraftAnswers): WizardDraft {
  return { version: 1, updated_at: new Date().toISOString(), ...answers };
}
