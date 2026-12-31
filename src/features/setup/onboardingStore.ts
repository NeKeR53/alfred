/** Le parcours de configuration ouvert, s’il y en a un. */
import { create } from "zustand";

/** `first` : depuis la première étape (juste après l’installation) ; `resume` : à la première étape incomplète. */
export type OnboardingStart = "first" | "resume";

interface OnboardingState {
  /** Module en cours de configuration, ou `null` quand le panneau est fermé. */
  module: string | null;
  start: OnboardingStart;
  /** Étape (`module/besoin`) sur laquelle ouvrir le parcours, à la place de la reprise : celle d’une page qui attend. */
  step?: string;
}

export const useOnboarding = create<OnboardingState>(() => ({ module: null, start: "resume" }));

/**
 * Ouvre l’onboarding d’un module, au-dessus de ce qui est affiché ; `step` l’ouvre directement sur l’étape d’un
 * compte (celui qui manque à une page).
 */
export function openOnboarding(module: string, start: OnboardingStart = "resume", step?: string) {
  useOnboarding.setState({ module, start, step });
}

export function closeOnboarding() {
  useOnboarding.setState({ module: null });
}
