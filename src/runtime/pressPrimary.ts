/**
 * Essai de l’action principale pour l’agent (`alfred verify`) : le cadre d’essai appuie l’action principale de la
 * barre du haut (`actions` du gabarit), sinon le bouton plein de la page (fond `--primary`, comme l’examen de
 * `check`). La coquille attend ensuite que la page n’ait plus de requête en cours. Le cadre d’essai est sec (`dryRun`,
 * coquille) : ses écritures ne partent pas, elles sont notées.
 *
 * Pourquoi : les agents disaient « vérifié » sur une capture, sans jamais toucher la page ; une action principale qui
 * plante (fonction absente, variable indéfinie) passait.
 */
import { pressTopBarPrimary } from "@alfred/sdk";
import { primaryColor } from "./reviewPage";

export interface PressResult {
  /** Libellé du bouton appuyé ; `null` sans action principale visible. */
  pressed: string | null;
}

function isShown(element: HTMLElement): boolean {
  const box = element.getBoundingClientRect();
  const style = getComputedStyle(element);
  return box.width > 0 && box.height > 0 && style.visibility !== "hidden" && style.display !== "none";
}

function isEnabled(element: HTMLElement): boolean {
  return !element.hasAttribute("disabled") && element.getAttribute("aria-disabled") !== "true";
}

/** Appuie l’action principale de la page, s’il y en a une. */
export function pressPrimary(doc: Document = document): PressResult {
  const topBar = pressTopBarPrimary();
  if (topBar !== null) return { pressed: topBar };
  const primary = primaryColor(doc);
  if (!primary) return { pressed: null };
  const button = [...doc.querySelectorAll<HTMLElement>("button,[role=button]")].find(
    (element) => isShown(element) && isEnabled(element) && getComputedStyle(element).backgroundColor === primary,
  );
  if (!button) return { pressed: null };
  const label = (button.getAttribute("aria-label") || button.textContent || "").trim().slice(0, 120);
  // Un clic du navigateur : React Aria le reçoit comme un appui (`onPress`).
  button.click();
  return { pressed: label };
}
