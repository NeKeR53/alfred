import type { ReactNode, RefObject } from "react";
import type { Action, Hue, SettingsMainSwitch, SettingsSearchEntry, SettingsSection } from "socle-ui";
import type { AgentDrawing } from "../features/roster/agentDrawing";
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

/** Ce qu’une rubrique des Réglages montre. Un simple tableau de sections suffit le plus souvent. */
export interface RubricView {
  sections: SettingsSection[];
  /** Rubrique pleine (socle-ui, D-644) : une liste sur toute la hauteur, à la place des sections. */
  content?: ReactNode;
  /** Boutons de la rubrique, dans la barre du haut (D-825). */
  actions?: Action[];
  /** Interrupteur de toute la rubrique, au bout de la barre du haut (D-825). */
  mainSwitch?: SettingsMainSwitch;
}

/**
 * Crochet React d’une rubrique, d’un onglet ou de la page d’un module : seul celui de la vue ouverte tourne. Il
 * reçoit le module de la page, et `""` ailleurs.
 */
export type RubricHook = (module: string) => RubricView | SettingsSection[];

/**
 * Charge le crochet à l’ouverture de la vue (`import()`) : le code d’une rubrique fermée n’est ni chargé ni monté. Une
 * fonction écrite une fois, hors des composants : elle identifie la vue déjà chargée.
 */
export type RubricLoader = () => Promise<RubricHook>;

/** Onglet d’une rubrique, dans la barre du haut. Le premier s’ouvre avec la rubrique. */
export interface RubricTab {
  id: string;
  label: string;
  load: RubricLoader;
}

/**
 * Rubrique intégrée des Réglages, dessinée par `SettingsPage` de Socle. Le menu et la recherche lisent cette
 * description : aucune commande, aucune rubrique montée.
 */
export interface BuiltInTab {
  id: string;
  label: string;
  /** Icône de l’entrée du menu, 16 px. */
  icon?: ReactNode;
  /** Groupe de l’entrée dans le menu. */
  group?: string;
  /** Titre du groupe, porté par sa première entrée. */
  groupTitle?: string;
  /** Vue de la rubrique sans onglets. */
  load?: RubricLoader;
  /** Onglets de la rubrique, deux au moins, à la place de `load`. */
  tabs?: RubricTab[];
  /** Mots de plus pour trouver la rubrique (D-202). */
  keywords?: string[];
  /** Réglages que la recherche trouve sans ouvrir la rubrique (D-826). */
  searchEntries?: SettingsSearchEntry[];
  /** Rubrique du profil créateur seulement. */
  creatorOnly?: boolean;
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
  /** Le dessin de son icône (AP-164). */
  glyph?: AgentDrawing;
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
