/** Ce qu’une page demande pour un emplacement de conversation, et sa place à l’écran. */

export interface SlotRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SlotGeometry {
  rect: SlotRect;
  visible: SlotRect;
  covered: SlotRect[];
}

export interface AgentSlot {
  slot: string;
  kind: "conversation" | "list";
  conversation?: string;
  selected?: string;
  fill: boolean;
  canCreate: boolean;
  /** Liste : les conversations de ce document de la page seulement ; absent, toutes, rangées par document. */
  document?: string;
  /**
   * Conversation tenue par Alfred pour le document ouvert (`AgentConversation` avec `agent`) : la vue offre
   * « Nouvelle conversation » et l’historique des conversations de la page.
   */
  managed?: boolean;
  /**
   * Seule conversation de la page, en pleine page : son nom et ses actions vont dans la barre du haut, sans bandeau
   * à elle. Posé par la coquille, jamais par la page.
   */
  topbar?: boolean;
}
