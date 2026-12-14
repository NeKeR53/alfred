/**
 * Vues de conversation : la vue d’un module que l’agent ouvre à droite d’une conversation Alfred (`alfred view open`).
 *
 * Le cœur vérifie la vue, puis demande à l’interface de l’ouvrir (`agent:view`). La vue est enregistrée avec la
 * conversation (`Conversation.view`) : elle revient quand on la rouvre. Ses données arrivent dans le cadre comme la
 * sélection de son hôte, `conversation:<id>` (`useConversationView` du SDK) ; un nouvel envoi les remplace sur place.
 */
import { useMemo } from "react";
import { messages } from "../../i18n";
import type { ResolvedPage } from "../../lib/types";
import { type FrameIdentity, frameServices, publishSelection } from "../../shell/frameBridge";
import { useShell } from "../../shell/store";
import type { ConversationView } from "./model";
import { useAgents } from "./store";

/** Hôte d’une vue de conversation : sa sélection porte les données de la vue. */
export const viewHost = (conversation: string) => `conversation:${conversation}`;

export type ViewRequest =
  | { action: "open"; conversation: string; view: string; title: string; data?: unknown }
  | { action: "close"; conversation: string };

/** Réponse à une demande `agent:view` du cœur. */
export async function answerViewRequest(request: ViewRequest): Promise<unknown> {
  const agents = useAgents.getState();
  const known =
    agents.loaded[request.conversation] ?? agents.headers.find((header) => header.id === request.conversation);
  if (!known) throw new Error("Conversation introuvable : la vue ne s’ouvre que dans une conversation d’Alfred.");
  await agents.ensureLoaded(request.conversation);
  if (request.action === "close") {
    const view = useAgents.getState().loaded[request.conversation]?.view;
    if (view && !view.closed) agents.update(request.conversation, { view: { ...view, closed: true } });
    return { closed: true };
  }
  const view: ConversationView = {
    view: request.view,
    title: request.title,
    data: request.data ?? null,
    at: Date.now(),
  };
  agents.update(request.conversation, { view });
  publishSelection(viewHost(request.conversation), view.data);
  return { shown: true };
}

/** Page déclarée d’une vue (`module/vue`), dans la vue de l’espace ; `undefined` si le module ne l’a plus. */
export function viewPage(reference: string | undefined): ResolvedPage | undefined {
  if (!reference) return undefined;
  return useShell.getState().snapshot?.conversationViews?.find((page) => page.reference === reference);
}

/** Ouvre ou ferme le panneau d’une vue : l’utilisateur la referme, la rouvre ; elle reste enregistrée. */
export function setViewOpen(conversation: string, open: boolean) {
  const agents = useAgents.getState();
  const view = agents.loaded[conversation]?.view ?? agents.headers.find((header) => header.id === conversation)?.view;
  if (!view || Boolean(view.closed) === !open) return;
  agents.update(conversation, { view: { ...view, closed: !open } });
}

/**
 * Action d’une vue qui parle à l’agent : le message part au nom de l’utilisateur, comme s’il l’avait tapé, marqué
 * d’un bloc « Depuis la vue … » que l’agent lit aussi.
 */
export async function sendFromView(identity: FrameIdentity, text: string) {
  const id = identity.conversation;
  if (!id) throw new Error("conversation.send est réservé à une vue de conversation.");
  const agents = useAgents.getState();
  await agents.ensureLoaded(id);
  const title = useAgents.getState().loaded[id]?.view?.title ?? identity.reference;
  await agents.send(
    id,
    {
      text,
      attachments: [],
      contexts: [
        {
          id: `vue-${Date.now()}`,
          title: messages().agent.views.fromView(title),
          text: messages().agent.views.fromViewDetail(title, identity.reference),
        },
      ],
    },
    { now: false },
  );
}

/** Branche les actions des vues sur les conversations : appelé une fois, par les services de la coquille. */
export function bindConversationViews() {
  frameServices.sendFromView = sendFromView;
}

/**
 * Ouverture du panneau de droite de la page Agent : quand la conversation ouverte a une vue, le panneau suit la vue
 * (ouvert à chaque envoi de l’agent, fermé par l’utilisateur) ; sinon, l’état choisi par l’utilisateur.
 */
export function useAgentDetailOpen(): {
  isDetailOpen?: boolean;
  onDetailOpenChange?: (open: boolean) => void;
} {
  const id = useAgents((state) => state.activeId);
  const closed = useAgents((state) => {
    const view = state.activeId ? state.loaded[state.activeId]?.view : undefined;
    return view ? Boolean(view.closed) : undefined;
  });
  return useMemo(
    () =>
      !id || closed === undefined
        ? {}
        : { isDetailOpen: !closed, onDetailOpenChange: (open: boolean) => setViewOpen(id, open) },
    [id, closed],
  );
}
