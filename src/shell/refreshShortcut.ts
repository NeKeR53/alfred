/**
 * F5 dans la coquille : appuie sur l’action « Actualiser » affichée (page interne, barre du haut), sinon demande à la
 * page de module affichée de s’actualiser. Le rechargement de la fenêtre par le webview est toujours empêché. Une
 * touche pressée dans un cadre arrive ici aussi (événement `shortcut` du cadre, rejoué par `PageFrame`).
 */
import { isCovered, isRefreshKey, pressRefresh } from "../sdk/refreshKey";

interface RefreshTarget {
  element: () => Element | null;
  shown: () => boolean;
  refresh: () => void;
}

const targets = new Set<RefreshTarget>();

/** Inscrit le cadre d’une page ; rend la fonction qui le retire. */
export function registerRefreshTarget(target: RefreshTarget): () => void {
  targets.add(target);
  return () => {
    targets.delete(target);
  };
}

/** Actualise la page affichée ; ne fait rien si elle n’a rien à actualiser ou si une modale la couvre. */
export function refreshShownPage() {
  if (pressRefresh(document) !== "none") return;
  for (const target of targets) {
    const element = target.element();
    if (!element || !target.shown() || isCovered(element) || element.closest("[hidden]")) continue;
    target.refresh();
  }
}

/** Pose le raccourci ; rend la fonction qui l’enlève. */
export function bindRefreshShortcut(target: Window = window): () => void {
  const onKey = (event: KeyboardEvent) => {
    // Déjà traitée : un terminal, qui donne F5 au programme en cours.
    if (!isRefreshKey(event) || event.defaultPrevented) return;
    event.preventDefault();
    if (!event.repeat) refreshShownPage();
  };
  target.addEventListener("keydown", onKey);
  return () => target.removeEventListener("keydown", onKey);
}
