/**
 * Notifications demandées par un agent (`alfred notify`, AP-14) : le cœur les annonce (`agent:notify`, une demande
 * `ask_ui`) et attend 10 s au plus. La fenêtre principale la réserve, la montre comme `shell.notify` d’une page
 * (surimpression et cloche, source : le nom de l’agent), l’envoie aussi au système si aucune fenêtre d’Alfred n’a le
 * focus, puis dit au cœur si le système l’a reçue. Sans fenêtre principale, personne ne la réserve : le cœur rend la
 * panne à l’agent à l’échéance, jamais un succès.
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { plain } from "../../lib/inlineText";
import { invoke, notifySystem, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { openConversation } from "../automations/agentRuns";
import { openAnnounced } from "../pill/api";
import { bindBell, readInPill } from "../pill/bell";
import { openThread } from "./threadActions";

export interface AgentNotifyRequest {
  requestId: string;
  title: string;
  body?: string | null;
  tone: "info" | "success" | "warning" | "error";
  source: string;
  /** Alfred l’a déjà dit et montré dans la pastille (AP-51) : le système n’a rien à répéter. */
  told?: boolean;
  /** Contenu annoncé : « Ouvrir » le montre en grand (AP-113). */
  content?: string | null;
  /** Sa carte dans la pile de la pastille, quand elle l’a dit (AP-130). */
  news?: string | null;
  conversation?: string;
  /** La suite d’une question répondue (AP-182). */
  settled?: boolean;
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
    // La cloche et le système ne mettent rien en forme (AP-183).
    const title = plain(request.title);
    const description = request.body ? plain(request.body) : undefined;
    const card = request.content ?? request.news;
    // La pastille le dit déjà, et la suite d’une question répondue ne laisse pas de ligne (AP-182).
    if (!(request.told && request.settled && request.tone !== "error"))
      notify({
        title,
        description,
        tone: request.tone,
        source: request.source,
        ...(request.told ? { quiet: true } : {}),
        ...(request.content ? { action: openAction(request) } : {}),
        ...(card ? { card } : {}),
        ...(card && !request.content && request.tone !== "error" ? { isPlain: true } : {}),
      });
    if (request.told) {
      await invoke("ui.resolve", { requestId: request.requestId, result: { system: false } });
      return;
    }
    // Une panne de la notification du système n’est pas « non reçue » : sa raison remonte à l’agent.
    const system = await notifySystem(title, description).then(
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

/** Une nouvelle que la pastille vient de dire (`pill/tell.rs`) : la cloche en garde une ligne, qui mène au même endroit. */
export interface PillTold {
  title: string;
  body?: string | null;
  failed: boolean;
  source: string;
  agent?: string;
  conversation?: string;
  page?: string;
  /** L’utilisateur a ce fil sous les yeux : la pastille se tait, l’app le montre en surimpression (AP-116). */
  toast?: boolean;
  /** Contenu annoncé : la ligne l’ouvre en grand, au lieu de la conversation (AP-113). */
  content?: string | null;
  /** Son numéro dans la pile de la pastille (AP-130). */
  news?: string | null;
}

type Target = Pick<PillTold, "agent" | "conversation" | "page" | "content">;

/** « Ouvrir » : ce qui est annoncé, en grand ; sans contenu, la page, le fil ou la conversation. */
function openAction({ agent, conversation, page, content }: Target) {
  const target = agent ? `agent:${agent}` : conversation;
  const open = () => {
    if (content) return openAnnounced(content, target);
    if (page) {
      useShell.getState().openPage(page);
      // La pastille annonçait la même page : son icône ne la compte plus.
      return invoke<unknown>("pill.seen", { conversation: `page:${page}` });
    }
    return agent ? openThread(agent) : conversation ? openConversation(conversation) : undefined;
  };
  return {
    label: messages().common.open,
    run: () => void Promise.resolve(open()).catch((error: unknown) => console.warn("Nouvelle non ouverte :", error)),
  };
}

function keepTold(told: PillTold) {
  const card = told.content ?? told.news;
  // Un contenu de plus du même travail : sa ligne dit le nouveau titre, l’ancienne est passée.
  if (card) readInPill([card]);
  notify({
    title: plain(told.title),
    description: told.body ? plain(told.body) : undefined,
    tone: told.failed ? "error" : "info",
    source: told.source,
    ...(told.toast ? {} : { quiet: true }),
    action: openAction(told),
    ...(card ? { card } : {}),
    ...(told.content || told.failed ? {} : { isPlain: true }),
  });
}

let bound = false;

/** À appeler une fois, dans la fenêtre principale : reprend aussi les notifications demandées avant son ouverture. */
export function bindAgentNotify() {
  if (bound) return;
  bound = true;
  onNativeEvent("pill:told", (payload) => keepTold(payload as PillTold));
  onNativeEvent("pill:contentsRead", (payload) => readInPill((payload as { contents: string[] }).contents));
  bindBell();
  onNativeEvent("agent:notify", (payload) => void handle(payload as AgentNotifyRequest));
  // La même lecture rend les contenus annoncés que personne n’a ouverts (sans `requestId`) : après un redémarrage, la
  // cloche est vide.
  void invoke<Array<AgentNotifyRequest | PillTold>>("ui.waiting", { name: "agent:notify" }).then(
    (waiting) => {
      for (const one of waiting ?? []) {
        if ("requestId" in one) void handle(one);
        else keepTold(one);
      }
    },
    (error: unknown) => console.warn("Notifications d’agent en attente non lues :", error),
  );
}
