/** Une automatisation d’un agent, dite pareil dans son suivi et sur sa fiche. */
import { messages } from "../../../i18n";
import { openActivity } from "../../activity/open";
import type { Automation } from "../../automations/model";

/** Pourquoi elle est à corriger : son dernier passage a échoué, ou le prochain échouerait. */
export function automationError(automation: Automation): string | undefined {
  if (!automation.running && !automation.listeningSince && automation.lastStatus === "error")
    return automation.lastError || messages().agentPanel.failed;
  return automation.problem ?? undefined;
}

/** Ses passages, avec leur compte rendu et « Reprendre avec … » (A-31). */
export const openRuns = (automation: Automation) =>
  openActivity({ history: { kind: automation.journal.kind, subject: automation.journal.subject } });
