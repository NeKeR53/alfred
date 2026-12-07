/**
 * F5 : actualise la page affichée, comme son bouton « Actualiser », sans recharger la fenêtre. Partagé par la coquille
 * et l’hôte des cadres : la touche, et la façon de trouver l’action « Actualiser » dans un document.
 */

type Keys = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">;

const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/**
 * F5 seul, ou Mod+R (Cmd+R sur Mac, Ctrl+R ailleurs), comme l’action normée `kind: "refresh"` du socle (D-499).
 * Ctrl+F5, Maj+F5 et les autres combinaisons restent au navigateur. La coquille prend la touche avant le socle : seule
 * la page affichée s’actualise, jamais une page gardée montée en arrière-plan.
 */
export function isRefreshKey(event: Keys): boolean {
  if (event.altKey || event.shiftKey) return false;
  if (event.key === "F5") return !event.metaKey && !event.ctrlKey;
  const mod = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  return mod && event.key.toLowerCase() === "r";
}

/** Libellé d’une action « Actualiser » : seul, ou avec la touche dans le libellé (« Relire le journal (F5) »). */
export function isRefreshLabel(label: string): boolean {
  const text = label.trim();
  return /^Actualiser$/i.test(text) || /\(F5\)$/i.test(text);
}

/** `pressed` : l’action est partie ; `blocked` : elle existe mais ne peut pas partir (désactivée, sous une modale). */
export type RefreshPress = "pressed" | "blocked" | "none";

/** L’élément est affiché (une page gardée montée est dans un bloc `hidden`). */
function isDisplayed(element: Element): boolean {
  if (element.closest("[hidden]")) return false;
  const check = (element as { checkVisibility?: () => boolean }).checkVisibility;
  return check ? check.call(element) : true;
}

/** L’élément est sous une modale ou un menu ouvert : on ne l’actionne pas. */
export function isCovered(element: Element): boolean {
  return element.closest("[inert], [aria-hidden='true']") !== null;
}

/**
 * Appuie sur l’action « Actualiser » du document : celle qui déclare le raccourci `F5` (`Action.shortcut`), sinon
 * celle qui porte ce libellé. Les actions d’une ligne de liste sont ignorées : elles n’actualisent pas la page.
 */
export function pressRefresh(root: ParentNode): RefreshPress {
  const buttons = [...root.querySelectorAll<HTMLElement>("button, [role='button']")].filter(
    (button) => !button.closest("[role='row'], [role='option']") && isDisplayed(button),
  );
  const declared = buttons.filter((button) => button.getAttribute("aria-keyshortcuts")?.split(/\s+/).includes("F5"));
  const named = buttons.filter((button) =>
    isRefreshLabel(button.getAttribute("aria-label") ?? button.textContent ?? ""),
  );
  const found = [...declared, ...named];
  const ready = found.find(
    (button) =>
      !isCovered(button) && !button.hasAttribute("disabled") && button.getAttribute("aria-disabled") !== "true",
  );
  if (!ready) return found.length > 0 ? "blocked" : "none";
  const focused = ready.ownerDocument.activeElement;
  ready.click();
  // La touche ne déplace pas le curseur : on continue d’écrire où l’on était.
  if (focused instanceof HTMLElement && focused !== ready.ownerDocument.activeElement && focused.isConnected)
    focused.focus({ preventScroll: true });
  return "pressed";
}
