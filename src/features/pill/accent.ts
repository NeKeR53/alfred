/**
 * Accent de l’espace ouvert, pour les fenêtres flottantes : lu dans le dernier espace connu de la fenêtre principale
 * (`alfred.start`, même origine), sans charger sa coquille. La fenêtre principale réécrit cet espace à chaque
 * changement (couleur, autre espace, fermeture) ; l’événement `storage` l’annonce ici, comme pour l’apparence
 * (`shell/appearance.ts`). Ni minuterie, ni lecture par le cœur.
 */

import { useSyncExternalStore } from "react";
import { localStore } from "../../lib/localStore";
import { accentColor } from "../../runtime/accent";

/** `START_CACHE_KEY` de `shell/store.ts`, recopiée pour ne pas charger la coquille ; `accent.test.tsx` les compare. */
export const START_KEY = "alfred.start";

/** Aucun espace, espace sans couleur ou cache illisible : l’accent du thème (`undefined`). */
function readAccent(): string | undefined {
  try {
    const cached = JSON.parse(localStore.read(START_KEY) ?? "null") as { snapshot?: { accent?: unknown } } | null;
    const accent = cached?.snapshot?.accent;
    return accentColor(typeof accent === "string" ? accent : undefined);
  } catch (error) {
    console.warn("Dernier espace connu illisible, accent du thème :", error);
    return undefined;
  }
}

/**
 * L’espace gardé est lu à l’ouverture puis à chaque annonce, jamais pendant un rendu. Cette première lecture est aussi
 * nécessaire : WebKit n’envoie `storage` qu’à une page qui a déjà lu son stockage.
 */
let accent = readAccent();

function follow(changed: () => void) {
  const read = () => {
    const next = readAccent();
    if (next === accent) return;
    accent = next;
    changed();
  };
  // `key` nul : tout le stockage a été vidé.
  const onStorage = (event: StorageEvent) => {
    if (event.key === START_KEY || event.key === null) read();
  };
  window.addEventListener("storage", onStorage);
  // Un changement entre le chargement du module et l’abonnement n’a pas été annoncé ici.
  read();
  return () => window.removeEventListener("storage", onStorage);
}

/** Accent de l’espace ouvert, à jour dès qu’il change dans la fenêtre principale. */
export const useSpaceAccent = () => useSyncExternalStore(follow, () => accent);
