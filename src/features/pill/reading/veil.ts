/**
 * Le fond flou de la grande vue vient de la fenêtre, pas de la page (`pill/veil.rs`, AP-124). La page dit au cœur quand
 * son contenu est là : le fond monte avec les feuilles, sans se montrer seul avant. Elle le redit quand le mode change.
 */
import { useEffect } from "react";
import { sayDrawn } from "../api";

export function useVeil(isShown: boolean): void {
  useEffect(() => {
    if (!isShown) return;
    const root = document.documentElement;
    const say = () =>
      void sayDrawn(root.dataset.theme === "dark").catch((error: unknown) =>
        console.warn("Fond de la grande vue inchangé :", error),
      );
    say();
    const mode = new MutationObserver(say);
    mode.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    return () => mode.disconnect();
  }, [isShown]);
}
