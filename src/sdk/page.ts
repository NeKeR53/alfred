/** SDK : contexte de la page, vues, fenêtres et coquille. */

import { useEffect, useRef, useState } from "react";
import { onShellEvent, request } from "./bridge";

// --- Coquille --------------------------------------------------------------------------------------------------

export interface PageContext {
  /** Référence de la page : « module/page ». */
  reference: string;
  module: string;
  page: string;
  /** « page » ou « panel ». */
  kind: "page" | "panel";
  /** Où la page est affichée : une section du menu, ou les Réglages (qui ont leur propre style de lignes). */
  surface: "section" | "settings";
  theme: "light" | "dark";
  /**
   * Langue de l’interface choisie par l’utilisateur (`fr`, `en`, `es`, `it`, `de`). Les composants de socle-ui la
   * suivent d’eux-mêmes (libellés, dates, nombres) ; une page qui écrit ses propres textes peut la lire ici.
   */
  locale: string;
  /** Pour un panneau : la sélection publiée par la page hôte (`shell.publish`). */
  selection: unknown;
  /**
   * Compte que montre la page : celui choisi pour le besoin qu’elle suit (`perInstance`), ou son seul compte. Passez-le
   * aux fonctions dans leur `input` (`{ instance }`). `null` quand la page n’a pas de compte, ou en a plusieurs.
   */
  instance: string | null;
  /**
   * Compte choisi pour chaque besoin de la page (`{ jira: "acme", confluence: "wiki" }`). Une fonction appelée par la
   * page vise d’office ces comptes : `client("jira")` y appelle `acme`.
   */
  accounts: Record<string, string>;
  /**
   * Entrée du menu de gauche ouverte dans la page (`menu.setEntries`), par exemple le produit choisi ; `null` quand
   * la page est ouverte par l’entrée de sa section, ou pour une fonction. Un panneau reçoit celle de sa page.
   */
  entry: { id: string; label: string; section?: string } | null;
  /**
   * Paramètres de la fenêtre ouverte sur un élément précis (`shell.openWindow("journal", { params })`), pour la page
   * et son panneau ; `null` ailleurs.
   */
  params: Record<string, unknown> | null;
  /**
   * Onglet ouvert sur un élément (`views.open`) que montre la page : l’élément à afficher. `null` dans un onglet fixe
   * de la section. Un panneau reçoit celui de sa page.
   */
  view: OpenedView | null;
  /**
   * Vue de conversation (`placement: { kind: "conversation" }`) : la conversation Alfred à droite de laquelle elle
   * s’affiche ; `null` ailleurs. Les données que l’agent lui passe sont dans `selection` (`useConversationView`).
   */
  conversation: { id: string } | null;
}

/** Élément porté par un onglet ouvert : ce que la page a passé à `views.open`. */
export interface OpenedView {
  id: string;
  label: string;
  params: Record<string, unknown> | null;
}

export interface ViewOptions {
  /** Identifiant de l’élément (`PROJ-42`) : rouvrir le même identifiant active l’onglet déjà ouvert. */
  id: string;
  /** Nom de l’élément, libellé de l’onglet (« PROJ-42 Paiement refusé »). */
  label: string;
  /** Objet JSON (16 Kio au plus), lu par la page dans `usePageContext().view.params`. */
  params?: Record<string, unknown>;
  /** Autre page du module à afficher dans l’onglet (« ticket ») ; par défaut, la page elle-même. */
  page?: string;
}

/**
 * Onglets ouverts sur un élément, dans la barre du haut (D-021) : après les onglets fixes de la section, fermables,
 * mémorisés d’un lancement à l’autre (dix par section au plus, le plus ancien se ferme). L’onglet rouvre la page sur
 * l’élément ; elle le lit dans `usePageContext().view`.
 */
export const views = {
  /** Ouvre un onglet pour un élément et l’affiche ; s’il est déjà ouvert, l’active (libellé et paramètres mis à jour). */
  open(options: ViewOptions): Promise<void> {
    return request<void>("views.open", { ...options });
  },
  /**
   * Ferme l’onglet de l’élément `id` ouvert par le module dans la section (sans argument : celui que montre la page).
   * L’onglet de gauche s’affiche s’il était actif. Rend faux si l’onglet n’était pas ouvert.
   */
  close(id?: string, options: { page?: string } = {}): Promise<boolean> {
    return request<boolean>("views.close", { ...(id !== undefined ? { id } : {}), ...options });
  },
};

/** Fenêtre ouverte sur un élément précis : ce que la page y lit, la clé qui ramène la même fenêtre, son titre. */
export interface WindowOptions {
  /** Objet JSON (16 Kio au plus), lu par la page dans `usePageContext().params`. */
  params?: Record<string, unknown>;
  /** La même clé ramène la fenêtre déjà ouverte ; par défaut, les paramètres eux-mêmes. */
  key?: string;
  /** Titre de l’élément, placé avant celui de la page : « Build #42 — Journal CI ». */
  title?: string;
}

/** Action d’une notification : une seule de `navigate`, `window` ou `function`. */
export interface NotificationAction {
  label: string;
  /** Page ouverte (« journal », ou « module/page ») ; `entry` l’ouvre sur une entrée de sa zone du menu. */
  navigate?: string;
  entry?: string;
  /** Page ouverte seule dans sa fenêtre, sur un élément précis. */
  window?: { page: string } & WindowOptions;
  /** Fonction du module appelée avec `input`. */
  function?: { id: string; input?: unknown };
}

export interface NotifyOptions {
  title: string;
  description?: string;
  tone?: "info" | "success" | "warning" | "error";
  /** Reste à l’écran jusqu’à ce que l’utilisateur la ferme ou choisisse une action. */
  persistent?: boolean;
  /** Deux au plus, en boutons : la surimpression montre la première, la cloche garde les deux. */
  actions?: NotificationAction[];
}

export const shell = {
  /**
   * Affiche une notification dans Alfred (surimpression et centre de notifications). Quand aucune fenêtre d’Alfred
   * n’est au premier plan, elle part aussi au centre de notifications du système.
   */
  notify(options: NotifyOptions) {
    return request<void>("shell.notify", options);
  },
  /** Ouvre une autre page de l’espace (« module/page », ou « module/page@suffixe » pour l’une de ses copies). */
  navigate(reference: string) {
    return request<void>("shell.navigate", { reference });
  },
  /**
   * Ouvre une page de l’espace seule dans sa propre fenêtre (sans argument : la page elle-même), ou ramène au
   * premier plan la fenêtre qui l’affiche déjà. Avec `params`, la fenêtre s’ouvre sur un élément précis : une
   * fenêtre par clé (par défaut, par jeu de paramètres).
   */
  openWindow(reference?: string, options: WindowOptions = {}) {
    return request<void>("shell.openWindow", { ...(reference ? { reference } : {}), ...options });
  },
  /** Affiche ou masque le panneau de droite de la page. */
  setPanelVisible(visible: boolean) {
    return request<void>("shell.setPanelVisible", { visible });
  },
  /** Publie la sélection courante de la page ; son panneau de droite la reçoit dans son contexte. */
  publish(selection: unknown) {
    return request<void>("shell.publish", { selection });
  },
  /** Ouvre une adresse web dans le navigateur du système. */
  openExternal(url: string) {
    return request<void>("shell.openExternal", { url });
  },
  /**
   * Envoie un message à l’autre cadre de la page : de la page vers son panneau de droite, ou du panneau vers sa
   * page. L’autre côté le reçoit avec `usePeerMessage`.
   */
  send(message: unknown) {
    return request<void>("shell.send", { message });
  },
};

/** Reçoit les messages envoyés par l’autre cadre de la page (`shell.send`). */
export function usePeerMessage(handler: (message: unknown) => void) {
  const latest = useRef(handler);
  latest.current = handler;
  useEffect(() => onShellEvent("peer", (message) => latest.current(message)), []);
}

let currentContext: PageContext | undefined;

/** Contexte de la page, tenu à jour (thème, sélection reçue par un panneau). */
export function usePageContext(): PageContext | undefined {
  const [context, setContext] = useState(currentContext);
  useEffect(() => {
    let active = true;
    void request<PageContext>("shell.context").then((value) => {
      currentContext = value;
      if (active) setContext(value);
    });
    const stop = onShellEvent("context", (payload) => {
      currentContext = payload as PageContext;
      setContext(currentContext);
    });
    return () => {
      active = false;
      stop();
    };
  }, []);
  return context;
}
