/**
 * Vues de conversation : les éléments qu’un module montre à droite d’une conversation Alfred, ouverts par l’agent
 * (`alfred view open`) ou par l’utilisateur, d’un lien de l’agent (`lib/viewLinks.ts`).
 *
 * Le même panneau montre un fichier de l’agent (`openFileTab`) et la fiche de l’agent (`toggleAgentProfile`), ouverts par
 * l’utilisateur : des onglets comme les autres, sans module.
 *
 * Le cœur vérifie la vue, puis demande à l’interface de l’ouvrir (`agent:view`). Chaque élément a sa clé et son onglet
 * dans le panneau de droite, après « Suivi » ; ils sont enregistrés avec la conversation (`Conversation.views`) et
 * reviennent quand on la rouvre. Les données d’un élément arrivent dans son cadre comme la sélection de son hôte,
 * `conversation:<id>:<clé>` (`useConversationView` du SDK) ; un nouvel envoi sous la même clé les remplace sur place.
 */

import type { TabItem } from "socle-ui";
import { create } from "zustand";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { localStore } from "../../lib/localStore";
import type { FrameIdentity } from "../../shell/frameIdentity";
import { publishSelection } from "../../shell/frameSelection";
import { frameServices } from "../../shell/frameServices";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { isAgentsWindow, showOnAgentPage } from "./agentsWindow";
import { conversationFileName, conversationFilePath } from "./lib/conversationFileKinds";
import { type ViewLink, viewFromLink } from "./lib/viewLinks";
import { type ConversationHeader, type ConversationView, DETAILS_TAB } from "./model";
import { useAgents } from "./store";
import { sendAnswer, sendUserMessage } from "./userWords";

/** Onglets d’éléments par conversation, au plus : au-delà, le plus ancien part. */
export const MAX_VIEWS = 20;

/** Vues d’Alfred lui-même, sans module : un fichier de l’agent, sa fiche. Une vue de module s’écrit `module/vue`. */
export const FILE_VIEW = "alfred:file";
export const PROFILE_VIEW = "alfred:profile";
const isOwn = (view: ConversationView) => view.view === FILE_VIEW || view.view === PROFILE_VIEW;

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

/**
 * Retire l’élément `key`. Sans clé, tous ceux des modules : un fichier ou la fiche ouverts par l’utilisateur restent.
 * L’onglet affiché revient au dernier élément, ou à « Suivi », s’il est retiré.
 */
function remove(conversation: string, key?: string) {
  const known = header(conversation);
  const views = known?.views ?? [];
  const kept = key === undefined ? views.filter(isOwn) : views.filter((view) => view.key !== key);
  if (kept.length === views.length) return;
  const tab = known?.tab && kept.some((view) => view.key === known.tab) ? known.tab : undefined;
  useAgents.getState().update(conversation, { views: kept.length ? kept : undefined, tab });
}

/** Montre un élément dans son onglet, et ouvre le panneau. */
function showTab(conversation: string, view: ConversationView) {
  const views = header(conversation)?.views ?? [];
  // Même clé : l’onglet garde sa place ; nouvelle clé : un onglet de plus, le plus ancien part au-delà de la limite.
  const next = views.some((candidate) => candidate.key === view.key)
    ? views.map((candidate) => (candidate.key === view.key ? view : candidate))
    : [...views, view].slice(-MAX_VIEWS);
  useAgents.getState().update(conversation, { views: next, tab: view.key, viewsHidden: undefined });
}

const fileKey = (reference: string) => `file:${conversationFilePath(reference)}`;

/** Chemin du fichier d’un onglet ; `undefined` pour un autre élément. */
export function fileOf(view: Pick<ConversationView, "view" | "data">): string | undefined {
  const path = view.view === FILE_VIEW ? (view.data as { path?: unknown } | null)?.path : undefined;
  return typeof path === "string" ? path : undefined;
}

/**
 * Ouvre un fichier de l’agent dans son onglet, à droite de sa conversation. `false` si ce panneau n’est pas sous les
 * yeux de l’utilisateur (conversation dans une page, dans une modale, fenêtre Agent détachée) : l’appelant le montre
 * alors sur place, sans changer de page.
 */
export function openFileTab(conversation: string, reference: string): boolean {
  if (isAgentsWindow() || useShell.getState().view.kind !== "agent") return false;
  if (useAgents.getState().activeId !== conversation || !header(conversation)) return false;
  const path = conversationFilePath(reference);
  showTab(conversation, {
    key: fileKey(reference),
    view: FILE_VIEW,
    title: conversationFileName(reference),
    data: { path },
    at: Date.now(),
  });
  return true;
}

/** Fichier affiché à droite de cette conversation, par son chemin. */
export function useShownFile(conversation: string | undefined): string | undefined {
  return useAgents((state) => {
    const known = conversation ? state.loaded[conversation] : undefined;
    const view = known?.viewsHidden ? undefined : shownView(known);
    return view && fileOf(view);
  });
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
  showTab(request.conversation, view);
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

/** L’utilisateur choisit un onglet du panneau : « Suivi » ou un élément. */
export function selectViewTab(conversation: string, tab: string) {
  const known = header(conversation);
  if (!known || (known.tab ?? DETAILS_TAB) === tab) return;
  useAgents.getState().update(conversation, { tab });
}

/** Élément affiché d’une conversation ; `undefined` sur « Suivi » ou sans élément. */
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
  await sendAnswer(id, text, () =>
    sendUserMessage(id, {
      text,
      attachments: [],
      contexts: [
        {
          id: `vue-${Date.now()}`,
          title: messages().agent.views.fromView(title),
          text: messages().agent.views.fromViewDetail(title, identity.reference),
        },
      ],
    }),
  );
}

/** Branche les actions des vues sur les conversations : appelé une fois, par les services de la coquille. */
export function bindConversationViews() {
  frameServices.sendFromView = sendFromView;
}

/** Fiche de l’agent affichée à droite de cette conversation. */
const showsProfile = (conversation: ConversationHeader | undefined) =>
  !conversation?.viewsHidden && shownView(conversation)?.view === PROFILE_VIEW;

/**
 * Bouton à côté du nom de l’agent (`pageSettings` de la barre du haut) : ouvre sa fiche à droite de sa conversation, ou
 * la ferme si elle est déjà affichée. Faux sans conversation : il n’y a pas de panneau où la montrer.
 */
export function toggleAgentProfile(): boolean {
  const id = useAgents.getState().activeId;
  const known = id ? header(id) : undefined;
  if (!id || !known) return false;
  if (showsProfile(known)) remove(id, PROFILE_VIEW);
  else showTab(id, { key: PROFILE_VIEW, view: PROFILE_VIEW, title: "", data: null, at: Date.now() });
  return true;
}

/** La fiche de l’agent est affichée : état du bouton à côté de son nom (`pageSettings.isOpen`). */
export function useAgentProfileOpen(): boolean {
  return useAgents((state) => showsProfile(state.activeId ? state.loaded[state.activeId] : undefined));
}

/** Panneau de l’agent fermé par l’utilisateur (AP-108), gardé dans cette fenêtre : lu sans attente au démarrage. */
const DETAILS_OPEN_KEY = "alfred.agents.detailsOpen";

/** Ouverture choisie du panneau ; ouvert tant que l’utilisateur ne l’a pas fermé (demande d’Alexandre, 2026-12-22). */
export const useAgentDetailsOpen = create<{ open: boolean }>(() => ({
  open: localStore.read(DETAILS_OPEN_KEY) !== "false",
}));

function setDetailsOpen(open: boolean) {
  localStore.write(DETAILS_OPEN_KEY, String(open));
  useAgentDetailsOpen.setState({ open });
}

/**
 * Ouverture du panneau de droite de la page Agent : quand la conversation ouverte a des éléments, le panneau les suit
 * (ouvert à chaque envoi de l’agent, fermé par l’utilisateur) ; sinon, l’état choisi par l’utilisateur, ouvert d’office
 * sur le suivi. Fermé, il n’est pas monté.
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
 * Onglets du panneau de droite de la page Agent : « Suivi », puis un onglet fermable par élément, dans l’ordre
 * d’ouverture. Sans élément, pas d’onglet : le panneau reste celui du suivi.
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
      ...views.map((view) => ({
        id: view.key,
        label: view.view === PROFILE_VIEW ? t.agent.views.profile : view.title,
        closable: true,
      })),
    ],
    selectedTab: shown?.key ?? DETAILS_TAB,
    onTabChange: (next) => selectViewTab(id, next),
    onTabClose: (key) => closeViewTab(id, key),
  };
}
