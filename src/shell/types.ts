import type { ReactNode, RefObject } from "react";
import type { Hue, SettingsCategoryStatus, SettingsSection } from "socle-ui";
import type { ResolvedPage } from "../lib/types";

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

/**
 * Un agent d’Alfred dans le menu (AP-15) : une entrée de la section « Agents », Alfred en haut, tous au même niveau.
 * Un clic ouvre son fil.
 */
export interface AgentEntry {
  id: string;
  name: string;
  /** Icône de son métier, donnée par le cœur (AP-52) ; Alfred et Builder ont la leur. */
  icon?: string;
  /** Son logo ou son image (D-722), en adresse `data:`. */
  iconUrl?: string;
  /** Sa couleur (D-722) ; absente : celle des agents. */
  hue?: Hue;
  /** Questions de ses conversations qui attendent l’utilisateur (`ask_user`). */
  questions: number;
  /** Passages en échec des automatisations dont il est responsable, pas encore vus (A-32). */
  alerts?: number;
  /** Une de ses conversations travaille (son fil, une tâche). */
  working: boolean;
}

/** Agents du menu de gauche : Alfred d’abord. */
export interface AgentZone {
  agents: AgentEntry[];
  /** Agent dont le fil, ou un ancien échange, est ouvert dans la page Agent. */
  activeAgent?: string;
  /** Ouvre le fil de l’agent. */
  onOpen: (agent: string) => void;
  /** La fiche de l’agent est affichée à droite de son fil (AP-108). */
  profileOpen: boolean;
  /** Ouvre la fiche de l’agent, ou la ferme. */
  onToggleProfile: (agent: string) => void;
}
