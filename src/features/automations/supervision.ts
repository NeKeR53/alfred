/**
 * Supervision d’une automatisation par son agent responsable (A-27 à A-32, docs/automatisations.md) : « Reprendre
 * avec <agent> » ouvre le fil du responsable avec le compte rendu du passage, et les échecs se disent jusqu’à ce que
 * l’utilisateur les voie. Le cœur range les comptes rendus et les compte (`automation_supervision.rs`).
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, notifySystem, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { openActivity } from "../activity/open";
import { setComposerDraft } from "../agent/drafts";
import { ensureThread, openThread } from "../agent/threadActions";

/** Compte rendu d’un passage, tel que le cœur le rend pour « Reprendre avec ». */
export interface RunReport {
  automation: string;
  name: string;
  owner: string;
  ownerName: string;
  /** Identifiant du compte rendu ; `null` pour un passage d’avant les comptes rendus. */
  report: number | null;
  at: string | null;
  status: string | null;
  text: string;
}

export const readReport = (automation: string, report?: number) =>
  invoke<RunReport>("automations.report", { id: automation, ...(report !== undefined ? { report } : {}) });

/** L’utilisateur a vu les échecs : tous, ou ceux d’un responsable. */
export function markFailuresSeen(owner?: string) {
  // En panne, le compteur garde sa valeur connue : il s’effacera à la prochaine visite.
  void invoke("automations.seen", owner ? { owner } : {}).catch((failure: unknown) =>
    console.warn("Échecs des automatisations non marqués vus :", errorMessage(failure)),
  );
}

/**
 * « Reprendre avec <agent> » (A-31) : le fil du responsable s’ouvre, avec le compte rendu du passage en contexte dans
 * la saisie. L’utilisateur écrit sa question ; rien ne part sans lui.
 */
export async function resumeWithAgent(automation: string, report?: number): Promise<void> {
  const t = messages().automations.supervision;
  try {
    const read = await readReport(automation, report);
    const thread = await ensureThread(read.owner, { name: read.ownerName });
    setComposerDraft(thread, {
      contexts: [
        { id: `automation-${automation}-${read.report ?? "last"}`, title: t.reportTitle(read.name), text: read.text },
      ],
    });
    await openThread(read.owner);
    markFailuresSeen(read.owner);
  } catch (failure) {
    notify({ title: t.resumeFailed, description: errorMessage(failure), tone: "error" });
  }
}

/** Alerte d’un passage (`automation:alert`, A-32) : un échec, toujours ; une action, si l’automatisation le demande. */
export interface AutomationAlert {
  kind: "failure" | "acted";
  automation: string;
  name: string;
  owner: string;
  ownerName: string;
  error?: string | null;
  report: number;
}

/** Montre l’alerte : une notification avec « Ouvrir » (son Historique) et « Reprendre avec <agent> ». */
export function showAlert(alert: AutomationAlert) {
  const t = messages().automations.supervision;
  const failed = alert.kind === "failure";
  const title = failed ? t.failedTitle(alert.name) : t.actedTitle(alert.name);
  const description = alert.error ?? undefined;
  notify({
    title,
    ...(description ? { description } : {}),
    tone: failed ? "error" : "info",
    source: alert.ownerName,
    action: { label: t.open, run: () => openActivity({ history: { kind: "automation", subject: alert.automation } }) },
    actions: [
      { label: t.resumeWith(alert.ownerName), run: () => void resumeWithAgent(alert.automation, alert.report) },
    ],
  });
  // Le système aussi : rien ne le montre quand Alfred est caché. Sa panne n’empêche pas la notification d’Alfred.
  void notifySystem(title, description).catch((failure: unknown) =>
    console.warn("Notification du système impossible :", errorMessage(failure)),
  );
}

let bound = false;

/** À appeler une fois, dans la fenêtre principale. */
export function bindAutomationAlerts() {
  if (bound) return;
  bound = true;
  onNativeEvent("automation:alert", (payload) => showAlert(payload as AutomationAlert));
}
