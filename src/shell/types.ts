import type { ReactNode, RefObject } from "react";
import type { SettingsSection } from "socle-ui";
import type { RowState } from "../features/agent/conversationTree";
import type { ResolvedPage } from "../lib/types";
import type { ZoneRow } from "./MenuZone";

/** Affiche une conversation d’agent dans le panneau de droite ; `close` rend la place au panneau de la page. */
export type AgentPanelRenderer = (conversation: string, close: () => void) => ReactNode;

/** Page agent d’un module, rendue par la coquille hors du cadre isolé : la page, et son panneau de droite. */
export interface AgentPageRenderer {
  main: (page: ResolvedPage, shown: boolean) => ReactNode;
  detail: (page: ResolvedPage) => ReactNode;
}

/**
 * Outils de la barre du haut pour la page affichée (« Corriger un élément ») ; `container` est la zone de la page,
 * où l’outil peut poser un calque.
 */
export type PageToolsRenderer = (page: ResolvedPage, container: RefObject<HTMLDivElement | null>) => ReactNode;

/**
 * Rubrique intégrée des Réglages, dessinée par `SettingsPage` de Socle. Elle décrit ses sections par des données
 * (`useSections`, un crochet React appelé seulement quand la rubrique est ouverte). `render` reste le repli : son
 * contenu devient le contenu libre d’une section unique.
 */
export interface BuiltInTab {
  id: string;
  label: string;
  /** Sections de la rubrique (`SettingsSection` de socle-ui) : lignes de réglage, actions, contenu libre. */
  useSections?: () => SettingsSection[];
  /** Repli : contenu libre de la rubrique, en une seule section. */
  render?: () => ReactNode;
  /** Rubrique pleine (socle-ui, D-644) : une liste et sa fiche sur toute la rubrique, à la place des sections. */
  content?: () => ReactNode;
  /** Mots de plus pour la recherche des Réglages (D-202). */
  keywords?: string[];
  /** Réglages : icône de l’entrée dans la navigation, 16 px. */
  icon?: ReactNode;
  /** Réglages : groupe de l’entrée ; un trait sépare deux groupes. */
  group?: string;
  /** Réglages : titre affiché au-dessus du groupe, porté par sa première entrée (« Espace de travail », « Alfred »). */
  groupTitle?: string;
}

/** État résumé des conversations de l’agent, affiché sur l’entrée Agent du menu. */
export interface AgentSummary {
  state: "attention" | "working" | "done";
  count: number;
  /** Réponses attendues, conversations au travail et à consulter : le libellé de l’entrée les cite toutes. */
  counts?: { attention: number; working: number; unread: number };
}

/**
 * Conversation de la zone Agent : une ligne du menu (`Sidebar.TreeItem`), avec ses signes et, pour une
 * coordinatrice, ses délégués en enfants.
 */
export interface ConversationRow extends ZoneRow {
  /** Icône d’état en tête de la ligne compacte, comme dans OneApp (D-628 de socle-ui). */
  state?: RowState;
  /** Étiquette grise à droite du titre : « Délégué de Ventes Q3 » pour un délégué resté en haut. */
  meta?: string;
  /** Délégués de la coordinatrice, sur un seul niveau, dans l’ordre où elle les a lancés. */
  children?: ConversationRow[];
  /** Ligne résumé de la coordinatrice repliée : « 3 délégués · 2 au travail ». */
  summary?: string;
  /** Coordinatrice dépliée d’office : un de ses délégués attend une réponse ou a échoué. */
  expanded?: boolean;
  /** Nœud d’un document de page (`origin.document`) : ses conversations en enfants ; identifiant du document. */
  document?: string;
}

/** Section du menu d’une page qui a des conversations d’agent (`origin.agent`), titrée par la page. */
export interface PageConversationSection {
  /** Référence de la page. */
  reference: string;
  title: string;
  rows: ConversationRow[];
  /** Activité la plus récente de ses conversations. */
  updatedAt: number;
}

/** Sections des pages qui ont des conversations d’agent, sous la zone Alfred. */
export interface PageConversationZones {
  sections: PageConversationSection[];
  /** Ouvre la page de la conversation et l’y montre. */
  onOpen: (id: string) => void;
  onAction: (id: string, action: string, value?: string) => void;
}

/** Zone de la page Agent dans le menu : ses conversations non archivées, sous l’entrée Agent. */
export interface AgentZone {
  rows: ConversationRow[];
  activeId?: string;
  visible?: number;
  onOpen: (id: string) => void;
  onAction: (id: string, action: string, value?: string) => void;
  /** Nouvelle conversation, comme Ctrl+N et la palette : un brouillon vide ouvert est repris plutôt que doublé. */
  onNew?: () => void;
}
