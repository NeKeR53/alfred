/**
 * Pont entre la pastille et les conversations d’agent (AP-2, AP-3). Le cœur demande un message à la coquille
 * (`pill:agent`), comme un passage d’automatisation : les conversations tournent dans la fenêtre principale (ou celle
 * des agents), pas dans la pastille.
 *
 * - Dit ou écrit dans la pastille : la conversation « Pastille » de l’agent Alfred, visible ensuite dans la page Agent.
 *   Supprimée ou archivée, elle est recréée ; son nouvel identifiant revient au cœur, qui le garde.
 * - Réponse à une question (`ask_user`, carte d’accord) : la conversation qui l’a posée. Disparue entre-temps : la
 *   réponse est refusée avec la raison, rien n’est envoyé ailleurs.
 *
 * Le message attend son tour dans la file si l’agent travaille ; la coquille rend le dernier message de son tour.
 * La durée maximale est tenue par le cœur (`ask_ui`).
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { lastAssistantText } from "../agent/model";
import { useAgents, waitForTurn } from "../agent/store";
import { letOwnerClaimFirst, openConversation } from "../automations/agentRuns";

export interface PillAgentRequest {
  requestId: string;
  conversation: string;
  text: string;
  /** Consignes jointes au message (pastille, question d’origine), sans identifiant. */
  contexts: Array<{ title: string; text: string }>;
  /** La conversation « Pastille » : la créer si elle manque. */
  pastille: boolean;
}

export interface PillAgentAnswer {
  conversation: string;
  status: "done" | "error" | "cancelled" | "gone";
  text: string;
  error?: string;
}

/** La conversation à écrire : la « Pastille » est créée (ou recréée) au besoin, une autre doit exister. */
async function target(request: PillAgentRequest): Promise<string | PillAgentAnswer> {
  if (!useAgents.getState().ready) await useAgents.getState().load();
  // `ensureLoaded` ne rejette pas : une conversation listée mais pas lue est une panne, pas une absence. Elle n’est
  // jamais remplacée par une neuve du même identifiant.
  await useAgents.getState().ensureLoaded(request.conversation);
  const store = useAgents.getState();
  const found = store.loaded[request.conversation];
  if (!found && store.headers.some((header) => header.id === request.conversation))
    throw new Error(store.loadError ?? messages().pill.conversationUnreadable);
  if (found && !found.archived) return found.id;
  if (!request.pastille) {
    const p = messages().pill;
    return {
      conversation: request.conversation,
      status: "gone",
      text: "",
      error: found ? p.conversationArchived : p.conversationDeleted,
    };
  }
  // Supprimée, ou archivée par l’utilisateur : une nouvelle « Pastille », l’ancienne reste où il l’a mise.
  const created = useAgents.getState().create({
    ...(found ? {} : { id: request.conversation }),
    title: messages().pill.conversationTitle,
  });
  return created.id;
}

/** Envoie le message, attend la fin de son tour et rend la réponse de l’agent. */
export async function runPillRequest(request: PillAgentRequest): Promise<PillAgentAnswer> {
  const found = await target(request);
  if (typeof found !== "string") return found;
  const id = found;
  const messageId = `pill-${request.requestId}`;
  // Le tour attendu est le sien : un tour de l’utilisateur peut finir avant.
  const ours = (async () => {
    for (;;) {
      const turn = await waitForTurn(id);
      if (turn.id === messageId) return turn;
    }
  })();
  await useAgents.getState().send(
    id,
    {
      text: request.text,
      attachments: [],
      contexts: request.contexts.map((context) => ({ id: crypto.randomUUID(), ...context })),
    },
    { messageId },
  );
  const turn = await ours;
  const status = turn.status === "error" ? "error" : turn.status === "cancelled" ? "cancelled" : "done";
  return { conversation: id, status, text: lastAssistantText(turn), ...(turn.error ? { error: turn.error } : {}) };
}

const handled = new Set<string>();

async function handle(request: PillAgentRequest) {
  if (handled.has(request.requestId)) return;
  handled.add(request.requestId);
  await letOwnerClaimFirst(request.conversation);
  let claimed: boolean;
  try {
    claimed = await invoke<boolean>("ui.claim", { requestId: request.requestId });
  } catch (error) {
    // Pas de réservation : une autre interface la prend, ou le cœur dit la panne dans la pastille à l’échéance.
    console.warn("Message de la pastille non réservé :", error);
    return;
  }
  if (!claimed) return;
  try {
    const answer = await runPillRequest(request);
    await invoke("ui.resolve", { requestId: request.requestId, result: answer });
  } catch (error) {
    await invoke("ui.resolve", { requestId: request.requestId, error: errorMessage(error) }).catch((failure: unknown) =>
      console.warn("Panne de la pastille non remise au cœur :", failure),
    );
  }
}

let bound = false;

/**
 * À appeler une fois au démarrage, dans la fenêtre principale et celle des agents. Reprend les demandes faites avant
 * l’ouverture de la coquille. « Ouvrir la conversation » (`pill:open`) n’est suivi que par la fenêtre principale.
 */
export function bindPillAgent() {
  if (bound) return;
  bound = true;
  onNativeEvent("pill:agent", (payload) => void handle(payload as PillAgentRequest));
  void invoke<PillAgentRequest[]>("ui.waiting", { name: "pill:agent" }).then(
    (waiting) => {
      for (const request of waiting ?? []) void handle(request);
    },
    (error: unknown) => console.warn("Messages de la pastille en attente non lus :", error),
  );
  if (!isSecondaryWindow())
    onNativeEvent("pill:open", (payload) => {
      const { conversation } = payload as { conversation: string };
      openConversation(conversation).catch((error: unknown) => console.warn("Conversation non ouverte :", error));
    });
}
