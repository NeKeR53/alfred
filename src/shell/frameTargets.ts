/** Page, onglet, fenêtre ou compteur nommé par un cadre, vérifié avant d’agir. */

import { messages } from "../i18n";
import { AlfredError } from "../lib/native";
import { isKnownPage } from "./badges";
import { copySuffix, declaredReference, type FrameIdentity, type Params } from "./frameIdentity";
import { findPage, isTabHidden } from "./navigationLayout";
import { sectionOfPage } from "./openViews";
import { pageWindowReference } from "./pageWindowMode";
import { useShell } from "./store";

/** Page de l’espace nommée par une page : « module/page », ou « page » de son propre module. */
export function namedPage(identity: FrameIdentity, page: unknown): string {
  const name = String(page ?? "");
  const reference = name.includes("/") ? name : `${identity.module}/${name}`;
  if (!isKnownPage(useShell.getState().snapshot, reference))
    throw new AlfredError({ message: `La page « ${reference} » n’existe pas dans l’espace de travail.` });
  return reference;
}

/** Options d’une fenêtre ouverte sur un élément : `params` (objet), `key` et `title`, vérifiés. */
export function windowOptions(params: Params) {
  const value = params.params;
  if (value !== undefined && value !== null && (typeof value !== "object" || Array.isArray(value)))
    throw new AlfredError({ message: "Les paramètres d’une fenêtre sont un objet : { params: { build: 42 } }." });
  return {
    ...(value ? { params: value as Record<string, unknown> } : {}),
    ...(params.key !== undefined && params.key !== null ? { key: String(params.key) } : {}),
    ...(params.title ? { title: String(params.title) } : {}),
  };
}

/**
 * Onglet demandé par `views.open` : la page du cadre (celle de son panneau), ou une autre page du module nommée par
 * `page` (depuis une copie, la copie de même suffixe si elle existe).
 */
export function viewTarget(identity: FrameIdentity, page: unknown): string {
  const own = identity.view?.page ?? identity.host ?? identity.reference;
  if (page === undefined || page === null || page === "") return own;
  const name = String(page);
  if (name.includes("/") && name.split("/")[0] !== identity.module)
    throw new AlfredError({
      message: 'Un onglet ouvre une page de son propre module : views.open({ page: "ticket" }).',
    });
  const named = name.includes("/") ? name : `${identity.module}/${name}`;
  const suffix = copySuffix(identity);
  const sibling = suffix && !named.includes("@") ? `${named}@${suffix}` : named;
  const snapshot = useShell.getState().snapshot;
  const found = snapshot ? (findPage(snapshot, sibling) ?? findPage(snapshot, named)) : undefined;
  if (!found) throw new AlfredError({ message: `La page « ${named} » n’existe pas dans l’espace de travail.` });
  return found.page.reference;
}

/** Section où le cadre ouvre ses onglets : celle de l’onglet qu’il montre, sinon celle de sa page. */
export function viewSection(identity: FrameIdentity): string {
  const section = identity.view?.section ?? sectionOfPage(identity.host ?? identity.reference, pageWindowReference());
  if (!section)
    throw new AlfredError({
      message: "Cette page n’est pas dans le menu (Réglages, capture) : elle n’ouvre pas d’onglet.",
    });
  return section;
}

/** Dernier onglet fixe d’une section : celui qui s’affiche quand on ferme le premier onglet d’élément actif. */
export function lastFixedTab(section: string): string | undefined {
  const snapshot = useShell.getState().snapshot;
  if (section.startsWith("fenêtre:")) return section.slice("fenêtre:".length);
  const pages = snapshot?.sections.find((candidate) => candidate.id === section)?.pages ?? [];
  return pages.filter((page) => !isTabHidden(snapshot, page)).at(-1)?.reference;
}

const BADGE_TARGET = {
  unnamed: 'Une fonction règle le compteur d’une page nommée : badge.set(3, { page: "boite" }).',
  refused: "Compteur refusé",
};
export const MENU_TARGET = {
  unnamed: 'Une fonction règle la zone du menu d’une page nommée : menu.setEntries([…], { page: "produits" }).',
  refused: "Menu refusé",
};

/**
 * Page dont un cadre règle le compteur : la sienne (un panneau, celle de sa page), ou une autre page de son module
 * nommée par `page` (« boite », ou « boite@instance »). Une fonction doit toujours nommer la page.
 */
export function badgeTarget(identity: FrameIdentity, page: unknown, what = BADGE_TARGET): string {
  let reference: string;
  if (typeof page === "string" && page) {
    const named = `${identity.module}/${page}`;
    // Depuis une copie (`…@recette`), une page sœur sans suffixe nommé est la copie de même suffixe, si elle existe.
    const suffix = copySuffix(identity);
    const sibling = suffix && !page.includes("@") ? `${named}@${suffix}` : named;
    reference = isKnownPage(useShell.getState().snapshot, sibling) ? sibling : named;
  } else if (identity.kind === "function") {
    throw new AlfredError({ message: what.unnamed });
  } else {
    reference = identity.host ?? identity.reference;
  }
  if (!isKnownPage(useShell.getState().snapshot, reference))
    throw new AlfredError({
      message: `${what.refused} : la page « ${reference} » n’existe pas dans l’espace de travail.`,
    });
  return reference;
}

export function badgeValue(value: unknown): number {
  const number = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(number)) throw new AlfredError({ message: "Le compteur attend un nombre." });
  return Math.trunc(number);
}

/** « La page « Titre » » de la page (ou de la page hôte d’un panneau), pour la boîte de révélation. */
export function pageTitle(identity: FrameIdentity): string {
  const reference = declaredReference(identity);
  const snapshot = useShell.getState().snapshot;
  const pages = [
    ...(snapshot?.sections.flatMap((section) =>
      section.pages.flatMap((page) => [page, ...(page.panel ? [page.panel] : [])]),
    ) ?? []),
    ...(snapshot?.settingsPages ?? []),
    ...(snapshot?.conversationViews ?? []),
  ];
  const title = pages.find((page) => page.reference === identity.reference || page.reference === reference)?.title;
  return messages().shell.services.pageSubjectId(title ?? reference);
}
