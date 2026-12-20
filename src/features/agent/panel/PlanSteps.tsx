import { Circle, CircleCheck, CircleDot } from "lucide-react";
import type { ReactNode } from "react";
import {
  currentPlanStep,
  type DetailSection,
  List,
  type ListItemData,
  PlanTracker,
  type PlanTrackerStep,
} from "socle-ui";
import { messages, useT } from "../../../i18n";
import type { PlanStep } from "../harness";
import type { ConversationRuntime } from "../model";

const STEP_ICON: Record<PlanStep["status"], typeof Circle> = {
  pending: Circle,
  inProgress: CircleDot,
  completed: CircleCheck,
};

/**
 * Étapes du plan de l’agent, rendues par `List` de socle-ui (la spec de `ProgressIndicator` renvoie à `List` pour une
 * liste de tâches), une ligne par étape : l’icône à gauche porte seule l’état (à faire, en cours, faite), nommé pour les
 * lecteurs d’écran ; le texte de l’étape en titre. Sans trait entre les étapes (`dividers={false}`, D-400).
 */
function PlanSteps({ steps }: { steps: readonly PlanStep[] }) {
  const t = useT();
  const items: ListItemData[] = steps.map((step, index) => {
    const Icon = STEP_ICON[step.status];
    return {
      id: String(index),
      title: step.text,
      visual: <Icon size={16} role="img" aria-label={t.agent.plan.steps[step.status]} />,
    };
  });
  return <List label={t.agent.plan.label} items={items} selectionMode="none" leading="icon" dividers={false} />;
}

/** Section « Plan » du panneau de la conversation, avec le compte des étapes faites ; rien sans plan. */
export function planSection(plan: readonly PlanStep[] | undefined): DetailSection | undefined {
  if (!plan?.length) return undefined;
  const done = plan.filter((step) => step.status === "completed").length;
  return {
    id: "conversation-plan",
    title: messages().agent.plan.title,
    // Point à gauche du titre (D-698) : plan fini, ou étapes encore à faire.
    indicator: {
      label: messages().agent.plan.done(done, plan.length),
      tone: done === plan.length ? "success" : "running",
    },
    content: <PlanSteps steps={plan} />,
  };
}

const TRACKER_STATUS: Record<PlanStep["status"], PlanTrackerStep["status"]> = {
  pending: "pending",
  inProgress: "in_progress",
  completed: "done",
};

/**
 * Suivi du plan au-dessus de la saisie (`PlanTracker` de socle-ui, zone `plan` de `ChatPage`) : seulement pendant la
 * réponse qui l’a posé, et tant qu’il reste une étape. Sinon rien, pour que le pied garde sa forme ordinaire. Le plan
 * complet reste dans le panneau de la conversation.
 */
export function livePlan(plan: readonly PlanStep[] | undefined, runtime: ConversationRuntime): ReactNode | undefined {
  if (!plan?.length || runtime.status === "idle" || !runtime.planLive) return undefined;
  const steps = plan.map((step) => ({ label: step.text, status: TRACKER_STATUS[step.status] }));
  return currentPlanStep(steps) < 0 ? undefined : <PlanTracker steps={steps} />;
}
