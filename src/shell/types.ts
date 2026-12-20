import type { ReactNode, RefObject } from "react";
import type { Hue, SettingsCategoryStatus, SettingsSection } from "socle-ui";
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
  /** Réglages : compteur gris de l’entrée du menu, jamais dans l’en-tête (socle-ui, D-680). */
  count?: number;
  /** Réglages : teinte de la tuile de l’en-tête (socle-ui, D-675, D-676). Le menu ne change pas. */
  hue?: Hue;
  /** Réglages : la phrase sous le titre de la rubrique (D-675). */
  intro?: string;
  /**
   * Rubrique décrite avec son état : ses sections, et ce qui marche ou manque (`status`) ou la progression d’un
   * parcours (`progress`), sous l’intro (D-675, D-677). À la place de `useSections`.
   */
  useRubric?: () => RubricView;
}

/** Ce qu’une rubrique des Réglages montre : ses sections, et son état ou sa progression. */
export interface RubricView {
  sections: SettingsSection[];
  status?: SettingsCategoryStatus;
  progress?: { done: number; total: number };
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
}

/**
 * Un agent d’Alfred dans le menu (AP-6) : son entrée, toujours visible (section d’entité de socle-ui, D-692), avec ses
 * conversations dessous. Alfred d’abord, Builder pour un créateur, puis les fiches validées de l’espace.
 */
export interface AgentZoneGroup {
  /** Identifiant de l’agent ; la teinte de son avatar en est tirée. */
  id: string;
  /** Nom de l’agent, titre de son entrée. */
  title: string;
  /** Avatar : l’icône d’un agent fourni d’office, sinon les initiales du nom. */
  icon?: "alfred" | "builder";
  rows: ConversationRow[];
  /** Questions de ses conversations qui attendent l’utilisateur (`ask_user`). */
  questions: number;
  /** Une de ses conversations travaille. */
  working: boolean;
  /** « + » de l’entrée : nouvelle conversation avec cet agent, et son libellé. */
  onNew?: () => void;
  newLabel?: string;
}

/** Zone de la page Agent dans le menu : ses conversations non archivées, sous l’entrée Agent. */
export interface AgentZone {
  /** Conversations d’Alfred (et celles d’un agent qui ne travaille plus ici). */
  rows: ConversationRow[];
  /** Une entrée par agent, Alfred d’abord ; sans elle, Alfred seul avec `rows`. */
  agents?: AgentZoneGroup[];
  activeId?: string;
  visible?: number;
  onOpen: (id: string) => void;
  onAction: (id: string, action: string, value?: string) => void;
  /** Nouvelle conversation, comme Ctrl+N et la palette : un brouillon vide ouvert est repris plutôt que doublé. */
  onNew?: () => void;
}
