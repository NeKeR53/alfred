/**
 * Notifications demandées par un agent (`alfred notify`, AP-14) : le cœur les annonce (`agent:notify`, une demande
 * `ask_ui`) et attend 10 s au plus. La fenêtre principale la réserve, la montre comme `shell.notify` d’une page
 * (surimpression et cloche, source : le nom de l’agent), l’envoie aussi au système si aucune fenêtre d’Alfred n’a le
 * focus, puis dit au cœur si le système l’a reçue. Sans fenêtre principale, personne ne la réserve : le cœur rend la
 * panne à l’agent à l’échéance, jamais un succès.
 */
import { errorMessage } from "../../lib/errors";
import { invoke, notifySystem, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";

export interface AgentNotifyRequest {
  requestId: string;
  title: string;
  body?: string | null;
  tone: "info" | "success" | "warning" | "error";
  source: string;
  /** Alfred l’a déjà dit et montré dans la pastille (AP-51) : le système n’a rien à répéter. */
  told?: boolean;
}

const handled = new Set<string>();

async function handle(request: AgentNotifyRequest) {
  if (handled.has(request.requestId)) return;
  handled.add(request.requestId);
  let claimed: boolean;
  try {
    claimed = await invoke<boolean>("ui.claim", { requestId: request.requestId });
  } catch (error) {
    // Pas de réservation : le cœur dit la panne à l’agent à l’échéance.
    console.warn("Notification d’agent non réservée :", error);
    return;
  }
  if (!claimed) return;
  try {
    const description = request.body ?? undefined;
    notify({ title: request.title, description, tone: request.tone, source: request.source });
    if (request.told) {
      await invoke("ui.resolve", { requestId: request.requestId, result: { system: false } });
      return;
    }
    // Une panne de la notification du système n’est pas « non reçue » : sa raison remonte à l’agent.
    const system = await notifySystem(request.title, description).then(
      (received) => ({ system: received }),
      (failure: unknown) => ({ system: false, systemError: errorMessage(failure) }),
    );
    await invoke("ui.resolve", { requestId: request.requestId, result: system });
  } catch (error) {
    await invoke("ui.resolve", { requestId: request.requestId, error: errorMessage(error) }).catch((failure: unknown) =>
      console.warn("Panne de notification non remise au cœur :", failure),
    );
  }
}

let bound = false;

/** À appeler une fois, dans la fenêtre principale : reprend aussi les notifications demandées avant son ouverture. */
export function bindAgentNotify() {
  if (bound) return;
  bound = true;
  onNativeEvent("agent:notify", (payload) => void handle(payload as AgentNotifyRequest));
  void invoke<AgentNotifyRequest[]>("ui.waiting", { name: "agent:notify" }).then(
    (waiting) => {
      for (const request of waiting ?? []) void handle(request);
    },
    (error: unknown) => console.warn("Notifications d’agent en attente non lues :", error),
  );
}
