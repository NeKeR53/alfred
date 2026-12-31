/** SDK : entrée du menu : pastille chiffrée et zones. */

import { useEffect, useRef } from "react";
import { onShellEvent, request } from "./bridge";

// --- Compteur de la page ---------------------------------------------------------------------------------------

export interface BadgeOptions {
  /**
   * Autre page du même module dont régler le compteur (« boite », ou « boite@instance »). Sans elle, la page
   * elle-même (un panneau règle celui de sa page). Obligatoire depuis une fonction.
   */
  page?: string;
}

/**
 * Compteur affiché en pastille sur l’entrée de la page dans le menu de gauche (somme des pages de la section) et
 * sur son onglet, tant qu’il est supérieur à zéro. Il est conservé d’un lancement à l’autre, jusqu’à ce que la page
 * ou une fonction de son module le change. Chaque appel rend la nouvelle valeur.
 */
export const badge = {
  /** Fixe le compteur (0 l’efface). */
  set(count: number, options: BadgeOptions = {}): Promise<{ count: number }> {
    return request("badge.update", { op: "set", value: count, ...options });
  },
  /** Ajoute `by` (1 par défaut, négatif pour retirer) ; le compteur ne descend pas sous zéro. */
  increment(by = 1, options: BadgeOptions = {}): Promise<{ count: number }> {
    return request("badge.update", { op: "increment", value: by, ...options });
  },
  /** Remet le compteur à zéro : la pastille disparaît. */
  clear(options: BadgeOptions = {}): Promise<{ count: number }> {
    return request("badge.update", { op: "set", value: 0, ...options });
  },
};

// --- Zone du menu de gauche ------------------------------------------------------------------------------------

/** État d’une entrée du menu, rendu en pastille : au travail, attend l’utilisateur, en échec, à surveiller, bon. */
export type MenuEntryStatus = "ok" | "warning" | "error" | "running" | "waiting";
export type MenuEntryColor = "steel" | "blue" | "violet" | "pink" | "red" | "orange" | "green" | "teal";

export interface MenuEntryAction {
  /** Reçu par la page dans `useMenuEntryAction`. `rename` ouvre la saisie du libellé dans la ligne. */
  id: string;
  label: string;
  /** Nom d’icône Lucide (`pencil`, `archive`, `app-window`). */
  icon: string;
  /** Fonction du module appelée avec `{ entry, action, page, value? }`, à la place de la page. */
  function?: string;
}

export interface MenuEntry {
  /** Identifiant, propre à la zone (identifiant du produit, de la ligne…). */
  id: string;
  label: string;
  /** Nom d’icône Lucide ; sans icône, la pastille d’état ou un point. */
  icon?: string;
  color?: MenuEntryColor;
  status?: MenuEntryStatus;
  /** Compteur en pastille, comme `badge`. */
  badge?: number;
  /** Autre page du module ouverte au clic (« vue »), sinon la page de la zone. */
  page?: string;
  /** Au plus trois actions, en icônes au survol de la ligne. */
  actions?: MenuEntryAction[];
}

export interface MenuZoneOptions {
  /** Titre discret au-dessus des entrées (« Produits ») ; un clic replie la zone. */
  title?: string;
  /** `page` (défaut) : l’ordre de `setEntries` ; `user` : l’utilisateur déplace les entrées avec Alt+↑ et Alt+↓. */
  order?: "page" | "user";
  /** Entrées montrées avant « Afficher plus » ; par défaut toutes. */
  visible?: number;
}

/**
 * Une fonction nomme la page dont elle règle la zone ; une page règle la sienne. `section` vise les entrées d’une
 * section créée par le module (`menu.addSection`), à la place de `page`.
 */
export interface MenuTarget {
  page?: string;
  section?: string;
}

/** Section du menu créée par le module pour une notion de l’utilisateur (`menu.addSection`). */
export interface MenuSection {
  /** Identifiant propre au module : minuscules, chiffres et tirets (« atlas »). */
  id: string;
  /** Titre de la section, au-dessus de ses entrées (« Atlas »). */
  title: string;
  /** Page du module qu’ouvre une entrée sans `page` (« projet ») ; par défaut, la page qui crée la section. */
  page?: string;
}

/**
 * Zone de la page dans le menu de gauche : des entrées sous l’entrée de sa section, après un petit séparateur. Elles
 * durent d’un lancement à l’autre ; un clic ouvre la page avec l’entrée (`usePageContext().entry`).
 */
export const menu = {
  /** Titre, ordre et nombre d’entrées visibles de la zone. */
  setZone(options: MenuZoneOptions, target: MenuTarget = {}): Promise<void> {
    return request<void>("menu.update", { op: "setZone", ...options, ...target });
  },
  /** Remplace toutes les entrées de la zone (200 au plus) ; une liste vide la vide. */
  setEntries(entries: MenuEntry[], target: MenuTarget = {}): Promise<void> {
    return request<void>("menu.update", { op: "setEntries", entries, ...target });
  },
  /** Change quelques champs d’une entrée (`null` efface un champ). */
  updateEntry(id: string, patch: Partial<Omit<MenuEntry, "id">>, target: MenuTarget = {}): Promise<void> {
    return request<void>("menu.update", { op: "updateEntry", id, patch, ...target });
  },
  removeEntry(id: string, target: MenuTarget = {}): Promise<void> {
    return request<void>("menu.update", { op: "removeEntry", id, ...target });
  },
  /** Retire la zone entière. */
  clear(target: MenuTarget = {}): Promise<void> {
    return request<void>("menu.update", { op: "clear", ...target });
  },
  /**
   * Crée une section du menu de gauche (un titre repliable) pour y ranger des entrées, ou renomme celle qui a déjà cet
   * `id`. Ses entrées : `setEntries(entries, { section: id })`. Écrite dans l’espace (un commit) ; elle part avec le
   * module. Rend vrai si elle est nouvelle.
   */
  addSection(section: MenuSection): Promise<boolean> {
    return request<boolean>("menu.sections", { op: "add", ...section });
  },
  /** Retire une section créée et ses entrées ; les données du module restent. Faux si elle n’y était plus. */
  removeSection(id: string): Promise<boolean> {
    return request<boolean>("menu.sections", { op: "remove", id });
  },
  /** Sections créées par le module. */
  listSections(): Promise<Array<Required<MenuSection>>> {
    return request<Array<Required<MenuSection>>>("menu.sections", { op: "list" });
  },
};

/** Action choisie sur une entrée de la zone : `value` porte le nouveau libellé d’un `rename`. */
export interface MenuEntryActionEvent {
  entry: string;
  action: string;
  value?: string;
}

/**
 * Reçoit les actions des entrées de la zone de la page, y compris celles choisies avant que la page ne soit
 * affichée : Alfred ouvre la page avec l’entrée, puis lui remet l’action.
 */
export function useMenuEntryAction(handler: (event: MenuEntryActionEvent) => void) {
  const latest = useRef(handler);
  latest.current = handler;
  useEffect(() => {
    const take = () =>
      void request<MenuEntryActionEvent[]>("menu.takeActions").then(
        (events) => {
          for (const event of events ?? []) latest.current(event);
        },
        () => undefined,
      );
    take();
    return onShellEvent("menuEntryAction", take);
  }, []);
}
