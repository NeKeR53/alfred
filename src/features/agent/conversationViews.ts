/**
 * Vues de conversation : les éléments qu’un module montre à droite d’une conversation Alfred, ouverts par l’agent
 * (`alfred view open`) ou par l’utilisateur, d’un lien de l’agent (`lib/viewLinks.ts`).
 *
 * Le cœur vérifie la vue, puis demande à l’interface de l’ouvrir (`agent:view`). Chaque élément a sa clé et son onglet
 * dans le panneau de droite, après « Détails » ; ils sont enregistrés avec la conversation (`Conversation.views`) et
 * reviennent quand on la rouvre. Les données d’un élément arrivent dans son cadre comme la sélection de son hôte,
 * `conversation:<id>:<clé>` (`useConversationView` du SDK) ; un nouvel envoi sous la même clé les remplace sur place.
 */
import type { TabItem } from "socle-ui";
import { create } from "zustand";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { type FrameIdentity, frameServices, publishSelection } from "../../shell/frameBridge";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { showOnAgentPage } from "./agentsWindow";
import { type ViewLink, viewFromLink } from "./lib/viewLinks";
import { type ConversationHeader, type ConversationView, DETAILS_TAB } from "./model";
import { useAgents } from "./store";

/** Onglets d’éléments par conversation, au plus : au-delà, le plus ancien part. */
export const MAX_VIEWS = 20;

/** Hôte du cadre d’un élément : sa sélection porte les données de l’élément. */
export const viewHost = (conversation: string, key: string) =>
  `conversation:${conversation}:${encodeURIComponent(key)}`;

export type ViewRequest =
  | { action: "open"; conversation: string; key?: string; view: string; title: string; data?: unknown }
  | { action: "close"; conversation: string; key?: string };

function header(conversation: string): ConversationHeader | undefined {
  const agents = useAgents.getState();
  return agents.loaded[conversation] ?? agents.headers.find((candidate) => candidate.id === conversation);
}

/** Retire l’élément `key` (tous sans clé) ; l’onglet affiché revient à « Détails » s’il est retiré. */
function remove(conversation: string, key?: string) {
  const known = header(conversation);
  const views = known?.views ?? [];
  const kept = key === undefined ? [] : views.filter((view) => view.key !== key);
  if (kept.length === views.length) return;
  const tab = known?.tab && kept.some((view) => view.key === known.tab) ? known.tab : undefined;
  useAgents.getState().update(conversation, { views: kept.length ? kept : undefined, tab });
}

/** Réponse à une demande `agent:view` du cœur. */
export async function answerViewRequest(request: ViewRequest): Promise<unknown> {
  const agents = useAgents.getState();
  if (!header(request.conversation))
    throw new Error("Conversation introuvable : la vue ne s’ouvre que dans une conversation d’Alfred.");
  await agents.ensureLoaded(request.conversation);
  if (request.action === "close") {
    remove(request.conversation, request.key);
    return { closed: true };
  }
  const key = request.key || request.view;
  const view: ConversationView = {
    key,
    view: request.view,
    title: request.title,
    data: request.data ?? null,
    at: Date.now(),
  };
  const views = header(request.conversation)?.views ?? [];
  // Même clé : l’onglet garde sa place ; nouvelle clé : un onglet de plus, le plus ancien part au-delà de la limite.
  const next = views.some((candidate) => candidate.key === key)
    ? views.map((candidate) => (candidate.key === key ? view : candidate))
    : [...views, view].slice(-MAX_VIEWS);
  agents.update(request.conversation, { views: next, tab: key, viewsHidden: undefined });
  publishSelection(viewHost(request.conversation, key), view.data);
  return { shown: true };
}

/**
 * Ouvre l’élément d’un lien de vue écrit par l’agent. Sa clé, sinon l’onglet qui montre déjà ces données, sinon un
 * onglet à lui : un lien rouvre aussi un onglet fermé. La vue n’a pas à exister : son onglet dit qu’elle manque.
 */
async function openViewLink(conversation: string, title: string, link: ViewLink): Promise<void> {
  await useAgents.getState().ensureLoaded(conversation);
  const known = header(conversation);
  // Comme `alfred view open` : une conversation liée à un module n’ouvre que ses vues.
  const module = known?.module ?? (known?.origin?.agent ? known.origin.reference.split("/")[0] : undefined);
  if (module && !link.view.startsWith(`${module}/`)) throw new Error(messages().agent.views.otherModule);
  const views = known?.views ?? [];
  const data = JSON.stringify(link.data ?? null);
  const open = link.key
    ? views.find((view) => view.key === link.key)
    : views.find((view) => view.view === link.view && JSON.stringify(view.data ?? null) === data);
  const declared = useShell.getState().snapshot?.conversationViews?.find((page) => page.reference === link.view);
  await answerViewRequest({
    action: "open",
    conversation,
    key: open?.key ?? link.key ?? (link.data ? `${link.view} ${data}` : link.view),
    view: link.view,
    title: open?.title || title || declared?.title || link.view,
    data: link.data ?? open?.data,
  });
  await showOnAgentPage(conversation);
}

function readLink(href: string) {
  try {
    return viewFromLink(href);
  } catch (cause) {
    throw new Error(messages().agent.views.unreadableLink, { cause });
  }
}

/** Clic sur un lien de vue d’un message : un lien illisible ou refusé le dit. */
export async function followViewLink(conversation: string, href: string): Promise<void> {
  try {
    const { title, link } = readLink(href);
    await openViewLink(conversation, title, link);
  } catch (error) {
    notify({
      title: messages().agent.openFailed,
      description: errorMessage(error),
      tone: "error",
    });
  }
}

/** L’utilisateur ferme l’onglet d’un élément. */
export function closeViewTab(conversation: string, key: string) {
  remove(conversation, key);
}

/** L’utilisateur choisit un onglet du panneau : « Détails » ou un élément. */
export function selectViewTab(conversation: string, tab: string) {
  const known = header(conversation);
  if (!known || (known.tab ?? DETAILS_TAB) === tab) return;
  useAgents.getState().update(conversation, { tab });
}

/** Élément affiché d’une conversation ; `undefined` sur « Détails » ou sans élément. */
export function shownView(conversation: Pick<ConversationHeader, "views" | "tab"> | undefined) {
  const views = conversation?.views;
  if (!views?.length || conversation?.tab === DETAILS_TAB) return undefined;
  return views.find((view) => view.key === conversation?.tab) ?? views.at(-1);
}

/** Ouvre ou ferme le panneau des éléments : l’utilisateur le referme, le rouvre ; ils restent enregistrés. */
export function setViewOpen(conversation: string, open: boolean) {
  const known = header(conversation);
  if (!known?.views?.length || Boolean(known.viewsHidden) === !open) return;
  useAgents.getState().update(conversation, { viewsHidden: open ? undefined : true });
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
  const title =
    useAgents.getState().loaded[id]?.views?.find((view) => viewHost(id, view.key) === identity.host)?.title ??
    identity.reference;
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

/** Panneau de l’agent ouvert par l’utilisateur (AP-17), gardé dans cette fenêtre : lu sans attente au démarrage. */
const DETAILS_OPEN_KEY = "alfred.agents.detailsOpen";

/** Ouverture choisie du panneau de l’agent ; fermé tant que l’utilisateur ne l’a pas ouvert. */
export const useAgentDetailsOpen = create<{ open: boolean }>(() => ({
  open: localStorage.getItem(DETAILS_OPEN_KEY) === "true",
}));

function setDetailsOpen(open: boolean) {
  localStorage.setItem(DETAILS_OPEN_KEY, String(open));
  useAgentDetailsOpen.setState({ open });
}

/**
 * Ouverture du panneau de droite de la page Agent : quand la conversation ouverte a des éléments, le panneau les suit
 * (ouvert à chaque envoi de l’agent, fermé par l’utilisateur) ; sinon, l’état choisi par l’utilisateur, fermé par
 * défaut comme dans T3 Code (AP-17) : le panneau de l’agent ne se monte qu’ouvert.
 */
export function useAgentDetailOpen(): {
  isDetailOpen?: boolean;
  onDetailOpenChange?: (open: boolean) => void;
} {
  const id = useAgents((state) => state.activeId);
  const hidden = useAgents((state) => {
    const conversation = state.activeId ? state.loaded[state.activeId] : undefined;
    return conversation?.views?.length ? Boolean(conversation.viewsHidden) : undefined;
  });
  const detailsOpen = useAgentDetailsOpen((state) => state.open);
  if (!id || hidden === undefined) return { isDetailOpen: detailsOpen, onDetailOpenChange: setDetailsOpen };
  return { isDetailOpen: !hidden, onDetailOpenChange: (open: boolean) => setViewOpen(id, open) };
}

/**
 * Onglets du panneau de droite de la page Agent : « Détails », puis un onglet fermable par élément, dans l’ordre
 * d’ouverture. Sans élément, pas d’onglet : le panneau reste celui des détails.
 */
export function useAgentDetailTabs():
  | { tabs: TabItem[]; selectedTab: string; onTabChange: (tab: string) => void; onTabClose: (tab: string) => void }
  | undefined {
  const t = useT();
  const id = useAgents((state) => state.activeId);
  const views = useAgents((state) => (state.activeId ? state.loaded[state.activeId]?.views : undefined));
  const tab = useAgents((state) => (state.activeId ? state.loaded[state.activeId]?.tab : undefined));
  if (!id || !views?.length) return undefined;
  const shown = shownView({ views, tab });
  return {
    tabs: [
      { id: DETAILS_TAB, label: t.agent.views.details },
      ...views.map((view) => ({ id: view.key, label: view.title, closable: true })),
    ],
    selectedTab: shown?.key ?? DETAILS_TAB,
    onTabChange: (next) => selectViewTab(id, next),
    onTabClose: (key) => closeViewTab(id, key),
  };
}
