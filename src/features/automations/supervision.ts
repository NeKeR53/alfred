/**
 * Supervision d’une automatisation par son agent responsable (A-27 à A-32, docs/automatisations.md) : « Reprendre
 * avec <agent> » ouvre le fil du responsable avec le compte rendu du passage, et les échecs se disent jusqu’à ce que
 * l’utilisateur les voie. Le cœur range les comptes rendus et les compte (`automations/supervision.rs`).
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { openActivity } from "../activity/open";
import { setComposerDraft } from "../agent/drafts";
import { formatDateTimeShort } from "../agent/lib/delivery";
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

/**
 * Alerte d’un passage (`automation:alert`, A-32) : un échec, toujours ; une action, si l’automatisation le demande ;
 * la fin d’une panne déjà dite ; et un travail qui n’est plus fait (AP-185), dit une fois.
 */
export interface AutomationAlert {
  kind: "failure" | "acted" | "recovered" | "stuck";
  automation: string;
  name: string;
  owner: string;
  ownerName: string;
  error?: string | null;
  /** Sans compte rendu pour un passage encore en cours. */
  report: number | null;
  /** « stuck » : depuis quand rien n’a abouti. */
  since?: string;
}

/** Montre l’alerte : une notification avec « Ouvrir » (son Historique) et « Reprendre avec <agent> ». */
export function showAlert(alert: AutomationAlert) {
  const t = messages().automations.supervision;
  const failed = alert.kind === "failure" || alert.kind === "stuck";
  const title =
    alert.kind === "stuck"
      ? t.stuckTitle(alert.name, formatDateTimeShort(Date.parse(alert.since ?? "")))
      : { failure: t.failedTitle, acted: t.actedTitle, recovered: t.recoveredTitle }[alert.kind](alert.name);
  const description = alert.error ?? undefined;
  notify({
    title,
    ...(description ? { description } : {}),
    tone: failed ? "error" : "info",
    source: alert.ownerName,
    // Alfred le dit et le montre dans la pastille (AP-51, `pill/tell.rs`) : la cloche en garde la trace.
    quiet: true,
    action: { label: t.open, run: () => openActivity({ history: { kind: "automation", subject: alert.automation } }) },
    actions: [
      {
        label: t.resumeWith(alert.ownerName),
        run: () => void resumeWithAgent(alert.automation, alert.report ?? undefined),
      },
    ],
  });
}

/**
 * A-36 : les automatisations qui lancent un agent directement sont arrêtées à la mise à jour. Le cœur les nomme une
 * seule fois par espace ; elles se confient à Alfred, qui les convertit en scripts.
 */
export async function sayStopped(): Promise<void> {
  const t = messages().automations.supervision;
  try {
    // Sans espace ouvert, la commande attend sa réouverture (`holdUntilSpaceReopened`).
    const stopped = await invoke<{ names: string[] } | null>("automations.stoppedNotice");
    if (!stopped) return;
    notify({
      title: t.stoppedTitle(stopped.names.length),
      description: t.stoppedDescription(stopped.names.join(", "), stopped.names.length),
      tone: "error",
      // La pastille le dit déjà (comme une alerte d’échec) : la cloche en garde la trace.
      quiet: true,
      action: { label: t.handToAlfred, run: () => void handToAlfred(stopped.names) },
    });
  } catch (failure) {
    console.warn("Automatisations arrêtées non dites :", errorMessage(failure));
  }
}

async function handToAlfred(names: string[]): Promise<void> {
  const t = messages().automations;
  try {
    const thread = await ensureThread();
    setComposerDraft(thread, { text: t.supervision.handDraft(names.join(", ")) });
    await openThread();
  } catch (failure) {
    notify({ title: t.alfredNotOpened, description: errorMessage(failure), tone: "error" });
  }
}

let bound = false;

/** À appeler une fois, dans la fenêtre principale. */
export function bindAutomationAlerts() {
  if (bound) return;
  bound = true;
  onNativeEvent("automation:alert", (payload) => showAlert(payload as AutomationAlert));
  void sayStopped();
  onNativeEvent("space:changed", () => void sayStopped());
}
