/** Qui est le cadre qui demande : sa page, sa copie, et le nom sous lequel il détient ses flux. */

import type { OpenedView } from "./openViews";

export interface FrameIdentity {
  kind: "page" | "panel" | "function";
  module: string;
  /** `module/page` ou `module/fonction`. */
  reference: string;
  /** Pour un panneau : la page hôte. */
  host?: string;
  /** Compte que montre la page quand elle n’en a qu’un (ou celui qu’elle suit) : `usePageContext().instance`. */
  instance?: string;
  /**
   * Comptes choisis pour la page, par besoin (`jira` → `acme`) ; pour un cadre de fonctions, ceux de la page qui l’a
   * appelé. `client(besoin)` y vise d’office le compte choisi.
   */
  accounts?: Record<string, string>;
  /**
   * Le cadre montre des données d’exemple : ses fonctions de connecteur rendent leurs exemples et aucune requête ne
   * part vers un service. La coquille le fixe, jamais le cadre.
   */
  examples?: boolean;
  /** Écoute « En continu » qui a son propre cadre de fonctions (A-35) : le cœur y rattache les lignes du Journal. */
  passage?: string;
  /** Cadre invisible chargé pour une capture de l’agent : il lit la recherche de la page sans prendre la barre. */
  capture?: boolean;
  /**
   * Cadre d’essai de l’agent (`alfred verify` appuie l’action principale) : ses lectures passent, ses écritures et ses
   * gestes ne partent pas ; ils sont notés (`takeDryRunRecord`). La coquille le fixe, jamais le cadre.
   */
  dryRun?: boolean;
  /**
   * Panneau capturé par l’agent avec un élément choisi (`selection` de `page_screenshot`) : il le reçoit à la place
   * de la sélection publiée par la page affichée.
   */
  selection?: { value: unknown };
  /**
   * Onglet ouvert sur un élément (`views.open`) que montre la page (ou la page d’un panneau), avec la section qui le
   * porte : `usePageContext().view`.
   */
  view?: OpenedView & { section: string };
  /**
   * Vue de conversation (`placement: { kind: "conversation" }`) : la conversation Alfred à droite de laquelle elle
   * s’affiche. Son hôte est `conversation:<id>` ; les données que l’agent lui passe arrivent comme sa sélection.
   */
  conversation?: string;
  /**
   * Numéro du cadre, fixé par la coquille : deux cadres de la même page (sa liste, un onglet ouvert sur un élément)
   * gardent chacun leurs flux et leurs objets Python.
   */
  frame?: string;
}

/** Détenteur des flux et des objets Python d’un cadre : lui seul, copie de page et numéro de cadre compris. */
export const holderOf = (identity: FrameIdentity) =>
  `${identity.kind}:${identity.reference}${identity.frame ? `#${identity.frame}` : ""}`;

/** Référence déclarée de la page (son modèle), sans le suffixe de sa copie (`module/page@recette`). */
export function declaredReference(identity: FrameIdentity): string {
  return identity.reference.replace(/@[^@/]*$/, "");
}

/** Suffixe de la copie que montre le cadre (`recette` pour `module/page@recette`), s’il en a un. */
export function copySuffix(identity: FrameIdentity): string | undefined {
  return /@([^@/]*)$/.exec(identity.host ?? identity.reference)?.[1];
}

/** Page d’un cadre, sans son module ni son suffixe de copie (« projet ») : la page par défaut d’une section créée. */
export function ownPageId(identity: FrameIdentity): string {
  return (identity.host ?? identity.reference).replace(/@[^@/]*$/, "").slice(identity.module.length + 1);
}

export type Params = Record<string, unknown>;

/** Événement poussé de la coquille vers le cadre qui a fait la demande. */
export type FramePush = (name: string, payload: unknown) => void;
