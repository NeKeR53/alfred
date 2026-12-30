/**
 * Le fond flou de la grande vue vient de la fenêtre, pas de la page (`pill/veil.rs`, AP-124). La page dit au cœur quand
 * son contenu est là : le fond monte avec les feuilles, sans se montrer seul avant. Elle le redit quand le mode change.
 * Un contenu n’est lu qu’une fois dessiné : `content` le nomme. Elle dit aussi pourquoi elle ne montre rien (AP-133).
 */
import { useEffect } from "react";
import { sayDrawn, sayUndrawn, type Undrawn } from "../core";

/** Où le code a échoué : genre de l’erreur et lignes de code. Son message n’y est pas, il cite parfois le contenu. */
export function placeOf(error: unknown): string {
  if (!(error instanceof Error)) return "";
  const lines = error.stack?.match(/[\w.-]+\.js:\d+:\d+/g) ?? [];
  return [error.name, ...lines.slice(0, 5)].join(" ");
}

/** La grande vue ne montre rien : le cœur la ferme et le dit. */
export function giveUp(cause: Undrawn, error?: unknown): void {
  void sayUndrawn(cause, placeOf(error)).catch((failure: unknown) =>
    console.warn("Grande vue vide non dite :", failure),
  );
}

export function useVeil(isShown: boolean, content?: string): void {
  useEffect(() => {
    if (!isShown) return;
    const root = document.documentElement;
    const say = () =>
      void sayDrawn(root.dataset.theme === "dark", content).catch((error: unknown) =>
        console.warn("Fond de la grande vue inchangé :", error),
      );
    say();
    const mode = new MutationObserver(say);
    mode.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    return () => mode.disconnect();
  }, [isShown, content]);
}
