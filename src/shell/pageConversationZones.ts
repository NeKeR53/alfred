/**
 * Sections du menu de gauche pour les conversations des pages (`origin.agent`) : une section par page qui en a, titrée
 * par la page, sous la zone Alfred. Mêmes lignes que la zone Alfred (`agentZone.ts`) ; les conversations sur un
 * document de la page (`origin.document`) en portent le titre en gris. Un seul niveau sous la section : ni nœud de
 * document, ni délégué rangé sous sa coordinatrice (il la suit, « Délégué de … » en gris).
 * Comme les sections par produit de OneApp : sections dans l’ordre alphabétique des pages, conversations dans l’ordre
 * choisi (`agentOrder`, comme la zone Alfred) ; une page sans conversation n’a pas de section.
 *
 * Un clic ouvre la page et lui demande de montrer la conversation (`openPageConversation`). Ces conversations restent
 * hors de la zone Alfred, de la page Agent, de la palette et de la pastille (`pageOrigin.ts`).
 */
import { type ConversationNode, conversationTree, delegateRole } from "../features/agent/conversationTree";
import type { ConversationHeader } from "../features/agent/model";
import { isPageConversation } from "../features/agent/pageOrigin";
import { useAgents } from "../features/agent/store";
import { type ConversationState, conversationState } from "../features/agent/summary";
import { useT } from "../i18n";
import type { Snapshot } from "../lib/types";
import { byOrder, conversationRow, failed, lastActivity } from "./agentZone";
import { findPage } from "./navigationLayout";
import { revealInPage } from "./pageReveal";
import { type AgentOrder, useShell } from "./store";
import type { ConversationRow, PageConversationSection, PageConversationZones } from "./types";

type Header = Pick<ConversationHeader, "id" | "origin" | "parent">;

/** Conversation de page qui porte l’origine : elle-même, ou la coordinatrice (à n’importe quel niveau) d’un délégué. */
function owner<T extends Header>(header: T, byId: ReadonlyMap<string, T>): T | undefined {
  const seen = new Set<string>();
  for (let current: T | undefined = header; current && !seen.has(current.id); ) {
    if (current.origin?.agent) return current;
    seen.add(current.id);
    current = current.parent ? byId.get(current.parent) : undefined;
  }
  return undefined;
}

/** Même nom, aux majuscules, accents et espaces près : « Présentation » et « presentation ». */
const sameName = (left: string, right: string) =>
  left.trim().localeCompare(right.trim(), undefined, { sensitivity: "base" }) === 0;

/**
 * Ligne d’une conversation de page, sans enfant : une section de page n’a qu’un niveau sous son titre. La coordinatrice
 * garde l’état de ses délégués (`familyState`) ; chaque délégué suit sa coordinatrice, avec « Délégué de … » en gris.
 */
function flatRow(node: ConversationNode, meta: string | undefined): ConversationRow {
  const {
    children: _children,
    summary: _summary,
    expanded: _expanded,
    meta: _meta,
    ...row
  } = conversationRow(node, false);
  return meta ? { ...row, meta } : row;
}

/** Document de la conversation en gris, sauf s’il porte le nom de la page : la section le dit déjà. */
function documentLabel(node: ConversationNode, sectionTitle: string): string | undefined {
  if (node.delegateOf) return node.delegateOf;
  const document = node.header.origin?.document?.title;
  return document && !sameName(document, sectionTitle) ? document : undefined;
}

/** Sections des pages qui ont des conversations commencées et non archivées, dans l’ordre alphabétique des pages. */
export function pageConversationSections(
  headers: readonly ConversationHeader[],
  stateOf: (header: ConversationHeader) => ConversationState,
  snapshot: Snapshot | null | undefined,
  agentOrder: AgentOrder = "created",
): PageConversationSection[] {
  const byId = new Map(headers.map((header) => [header.id, header]));
  const visible = headers.filter((header) => header.started && !header.archived && isPageConversation(header, byId));
  const pages = new Map<string, { title: string; nodes: ConversationNode[] }>();
  for (const node of conversationTree(visible, stateOf, headers)) {
    const origin = owner(node.header, byId)?.origin;
    if (!origin) continue;
    const page = pages.get(origin.reference) ?? { title: origin.title, nodes: [] };
    page.nodes.push(node);
    pages.set(origin.reference, page);
  }
  return [...pages]
    .map(([reference, { title, nodes }]): PageConversationSection => {
      nodes.sort(byOrder(agentOrder));
      const current = snapshot ? findPage(snapshot, reference)?.page.title : undefined;
      const sectionTitle = current || title || reference;
      return {
        reference,
        title: sectionTitle,
        rows: nodes.flatMap((node) => [
          flatRow(node, documentLabel(node, sectionTitle)),
          ...node.delegates.map((delegate) =>
            flatRow(delegate, delegateRole(delegate.header, headers) ?? delegate.delegateOf),
          ),
        ]),
        updatedAt: Math.max(...nodes.map(lastActivity)),
      };
    })
    .sort((left, right) => left.title.localeCompare(right.title) || left.reference.localeCompare(right.reference));
}

/**
 * Ouvre la page d’une conversation et la lui fait montrer : une page agent la prend dans `pageConversation`, une page
 * du SDK reçoit `agentForked` (depuis la conversation qu’elle montre) et l’action d’emplacement `open`, avec le
 * document de la conversation pour le rouvrir.
 */
export function openPageConversation(header: ConversationHeader, headers: readonly ConversationHeader[]) {
  const byId = new Map(headers.map((known) => [known.id, known]));
  const origin = owner(header, byId)?.origin;
  if (!origin) return;
  const shell = useShell.getState();
  const from = shell.pageConversation[origin.reference] ?? header.id;
  shell.openPage(origin.reference);
  const document = header.origin?.document?.id;
  revealInPage(origin.reference, { conversation: header.id, ...(document ? { document } : {}) });
  shell.showPageConversation(origin.reference, header.id, from);
}

/** Sections des conversations de page, pour le menu de gauche. */
export function usePageConversationZones(): PageConversationZones {
  const text = useT().shell.agentZone;
  const headers = useAgents((state) => state.headers);
  const runtime = useAgents((state) => state.runtime);
  const snapshot = useShell((state) => state.snapshot);
  const order = useShell((state) => state.agentOrder);
  // React Compiler garde l’objet tant que les conversations, leur état et l’espace ne changent pas.
  return {
    sections: pageConversationSections(
      headers,
      (header) => conversationState(header, runtime[header.id]),
      snapshot,
      order,
    ),
    onOpen: (id) => {
      const known = useAgents.getState().headers;
      const header = known.find((candidate) => candidate.id === id);
      if (header) openPageConversation(header, known);
    },
    onAction: (id, action, value) => {
      const agents = useAgents.getState();
      if (action === "rename" && value) void agents.rename(id, value).catch(failed(text.notRenamed));
      else if (action === "archive") void agents.archive(id).catch(failed(text.notArchived));
    },
  };
}
