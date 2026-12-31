/**
 * Mode clair ou sombre des fenêtres flottantes, à jour en direct : celui choisi dans les Réglages, sinon celui du
 * système. La fenêtre principale garde le choix dans la vue web (`alfred.mode`, même origine) ; l’événement `storage`
 * l’annonce ici, comme l’accent (`accent.ts`). Ni minuterie, ni lecture par le cœur.
 */

import { localStore } from "../../lib/localStore";

/** `MODE_CACHE_KEY` de `shell/store.ts`, recopiée pour ne pas charger la coquille ; `mode.test.ts` les compare. */
export const MODE_KEY = "alfred.mode";

const DARK = "(prefers-color-scheme: dark)";

/** Le choix gardé ; aucun choix ou stockage illisible : le système. */
function chosen(): "light" | "dark" | undefined {
  try {
    const kept = localStore.read(MODE_KEY);
    return kept === "light" || kept === "dark" ? kept : undefined;
  } catch (error) {
    console.warn("Mode choisi illisible, mode du système :", error);
    return undefined;
  }
}

/** Pose le mode sur la page, puis à chaque changement. Rend de quoi arrêter. */
export function followMode(): () => void {
  const system = window.matchMedia(DARK);
  const apply = () => {
    document.documentElement.dataset.theme = chosen() ?? (system.matches ? "dark" : "light");
  };
  // `key` nul : tout le stockage a été vidé.
  const onStorage = (event: StorageEvent) => {
    if (event.key === MODE_KEY || event.key === null) apply();
  };
  apply();
  system.addEventListener("change", apply);
  window.addEventListener("storage", onStorage);
  return () => {
    system.removeEventListener("change", apply);
    window.removeEventListener("storage", onStorage);
  };
}
