/**
 * Conversations rangées comme dans le menu de gauche : chaque délégué sous sa coordinatrice, sur un seul niveau
 * (`Sidebar.TreeItem`, D-042 et D-056 de socle-ui). Le menu et le suivi des conversations partent de cet arbre.
 *
 * - Un délégué dont la coordinatrice n’est pas affichée (archivée, supprimée) reste en haut et dit de qui il est le
 *   délégué.
 * - Les délégués suivent l’ordre où la coordinatrice les a lancés : leur place ne change pas avec leur état.
 * - La coordinatrice montre l’état de ses délégués : l’un travaille, elle est « au travail », sauf s’il est un autre
 *   agent ; l’un attend une réponse, elle l’attend aussi. Elle s’ouvre dépliée quand l’un d’eux attend une réponse ou a échoué.
 */
import { messages } from "../../i18n";
import { isOwnWork } from "./backgroundWork";
import type { ConversationHeader } from "./model";
import type { ConversationState } from "./summary";

/**
 * Fin du titre d’un délégué (`delegation.ts`) ; sous sa coordinatrice, sa place le dit déjà. Marque enregistrée dans le
 * titre et toujours retirée à l’affichage : elle ne se traduit pas.
 */
const DELEGATE_SUFFIX = " · délégué";

export interface ConversationNode {
  header: ConversationHeader;
  /** État de la conversation elle-même. */
  state: ConversationState;
  /** Titre affiché : celui d’un délégué perd « · délégué ». */
  label: string;
  /** Délégués de la coordinatrice, dans l’ordre où elle les a lancés. */
  delegates: ConversationNode[];
  /** Délégué dont la coordinatrice n’est pas dans la liste : « Délégué de Ventes Q3 », ou « Délégué » sans elle. */
  delegateOf?: string;
}

/** Titre d’une conversation, sans « · délégué » pour un délégué (un délégué renommé garde son titre). */
export function conversationLabel(header: Pick<ConversationHeader, "title" | "parent">): string {
  const title = header.title || messages().agent.newConversation;
  if (!header.parent || !title.endsWith(DELEGATE_SUFFIX)) return title;
  return title.slice(0, -DELEGATE_SUFFIX.length).trim() || title;
}

/** Rôle d’un délégué hors de sa coordinatrice : « Délégué de Ventes Q3 », ou « Délégué » si elle n’existe plus. */
export function delegateRole(
  header: Pick<ConversationHeader, "parent">,
  known: readonly Pick<ConversationHeader, "id" | "title">[],
): string | undefined {
  if (!header.parent) return undefined;
  const coordinator = known.find((candidate) => candidate.id === header.parent);
  return coordinator ? messages().agent.tree.delegateOf(coordinator.title) : messages().agent.tree.delegate;
}

/**
 * Arbre des conversations `visible` (commencées, non archivées), dans leur ordre : les délégués passent sous leur
 * coordinatrice quand elle est visible et n’est pas elle-même déléguée (un seul niveau). `known` contient toutes
 * les conversations, archivées comprises, pour nommer la coordinatrice d’un délégué resté en haut.
 */
export function conversationTree(
  visible: readonly ConversationHeader[],
  stateOf: (header: ConversationHeader) => ConversationState,
  known: readonly ConversationHeader[] = visible,
): ConversationNode[] {
  const byId = new Map(visible.map((header) => [header.id, header]));
  const nodes = new Map<string, ConversationNode>(
    visible.map((header) => [
      header.id,
      { header, state: stateOf(header), label: conversationLabel(header), delegates: [] },
    ]),
  );
  const top: ConversationNode[] = [];
  for (const header of visible) {
    const node = nodes.get(header.id);
    if (!node) continue;
    const coordinator = header.parent ? byId.get(header.parent) : undefined;
    // Ce qu’un délégué a confié reste en haut plutôt qu’au troisième niveau.
    if (coordinator && !coordinator.parent && coordinator.id !== header.id)
      nodes.get(coordinator.id)?.delegates.push(node);
    else {
      node.delegateOf = delegateRole(header, known);
      top.push(node);
    }
  }
  for (const node of top) node.delegates.sort((left, right) => left.header.createdAt - right.header.createdAt);
  return top;
}

const isWorking = (state: ConversationState) => state === "working" || state === "waiting";

/**
 * État que montre la ligne : celui de la conversation, sauf qu’une coordinatrice prend celui d’un délégué qui attend
 * une réponse, puis d’un délégué au travail. Une mission menée par un autre agent ne la met pas au travail (AP-115).
 */
export function familyState(node: ConversationNode): ConversationState {
  const delegates = node.delegates.map((delegate) => delegate.state);
  if (node.state === "attention" || delegates.includes("attention")) return "attention";
  if (node.state === "error" || isWorking(node.state)) return node.state;
  if (node.delegates.some(({ header, state }) => isWorking(state) && isOwnWork(header, node.header))) return "working";
  return node.state;
}

/** Icône d’état en tête d’une ligne du menu (`Sidebar.TreeItem` compact, D-628 de socle-ui). */
export type RowState = "question" | "error" | "running" | "done" | "idle";

/**
 * Icône d’état de la ligne, comme dans la section Agents de OneApp : « ? » si elle ou un délégué attend une réponse ;
 * l’alerte si elle ou un délégué a échoué ; la roue si elle ou un délégué travaille ; la coche si elle a fini sans
 * être lue ; sinon la bulle.
 */
export function rowState(node: ConversationNode): RowState {
  const delegates = node.delegates.map((delegate) => delegate.state);
  if (node.state === "attention" || delegates.includes("attention")) return "question";
  if (node.state === "error" || delegates.includes("error")) return "error";
  if (isWorking(familyState(node))) return "running";
  return node.state === "done" ? "done" : "idle";
}

/** Coordinatrice dépliée d’office dans la liste de la page Agent : un de ses délégués travaille ou attend une réponse. */
export function delegatesActive(node: ConversationNode): boolean {
  return node.delegates.some((delegate) => isWorking(delegate.state) || delegate.state === "attention");
}

/** Coordinatrice dépliée d’office dans le menu, comme dans OneApp : un de ses délégués attend une réponse ou a échoué. */
export function delegatesAlert(node: ConversationNode): boolean {
  return node.delegates.some((delegate) => delegate.state === "attention" || delegate.state === "error");
}

/**
 * Ligne résumé d’une coordinatrice repliée : le nombre de délégués, puis ceux qui attendent une réponse, ceux au
 * travail et ceux en échec (« 3 délégués · 1 réponse attendue · 2 au travail »). Les non-lus, Socle les ajoute.
 */
export function delegatesSummary(node: ConversationNode): string | undefined {
  if (!node.delegates.length) return undefined;
  const count = (wanted: (state: ConversationState) => boolean) =>
    node.delegates.filter((delegate) => wanted(delegate.state)).length;
  const attention = count((state) => state === "attention");
  const working = count(isWorking);
  const failed = count((state) => state === "error");
  const t = messages().agent.tree;
  return [
    t.delegates(node.delegates.length),
    attention ? t.awaitingAnswers(attention) : "",
    working ? t.working(working) : "",
    failed ? t.failed(failed) : "",
  ]
    .filter(Boolean)
    .join(" · ");
}
