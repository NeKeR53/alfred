import type { ReactNode } from "react";
import { currentPlanStep, PlanTracker, type PlanTrackerStep } from "socle-ui";
import type { PlanStep } from "../harness";
import type { Conversation, ConversationRuntime } from "../model";

const TRACKER_STATUS: Record<PlanStep["status"], PlanTrackerStep["status"]> = {
  pending: "pending",
  inProgress: "in_progress",
  completed: "done",
};

/**
 * Suivi du plan posé sur la saisie (`PlanTracker` de socle-ui, zone `plan` de `ChatPage`) : seulement pendant la
 * réponse qui l’a posé, et tant qu’il reste une étape. Une réponse arrêtée ou en erreur le laisse en pause, avec
 * « Reprendre » (`onResume`) ; une réponse finie le retire.
 */
export function livePlan(
  { plan, turns }: Pick<Conversation, "plan" | "turns">,
  runtime: ConversationRuntime,
  onResume: () => void,
): ReactNode | undefined {
  if (!plan?.length || !runtime.planLive) return undefined;
  const ended = turns.at(-1)?.status;
  const paused = runtime.status === "idle";
  if (paused && ended !== "cancelled" && ended !== "error") return undefined;
  const steps = plan.map((step) => ({ label: step.text, status: TRACKER_STATUS[step.status] }));
  if (currentPlanStep(steps) < 0) return undefined;
  return <PlanTracker steps={steps} isPaused={paused} {...(paused ? { onResume } : {})} />;
}
