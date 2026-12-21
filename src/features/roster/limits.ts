/**
 * Limites d’un agent, telles que sa fiche les montre (AP-55) : sans limite, il fait tout. Chaque limite est l’inverse
 * d’un droit de `withoutAsking`, que le cœur garde. « Même pour un brouillon » comprend « avant d’envoyer ».
 */
import type { FreeAction } from "./store";

export const LIMITS = ["exterieur", "brouillon", "espace", "ecoute"] as const satisfies readonly FreeAction[];

export function limitsOf(free: readonly FreeAction[]): FreeAction[] {
  return LIMITS.filter((limit) => !free.includes(limit) && !(limit === "brouillon" && free.includes("exterieur")));
}

export function freeOf(limits: readonly string[]): FreeAction[] {
  const free: FreeAction[] = (["espace", "exterieur", "ecoute"] as const).filter((action) => !limits.includes(action));
  // Demander avant d’envoyer laisse préparer un brouillon, sauf si cette limite est posée aussi.
  if (limits.includes("exterieur") && !limits.includes("brouillon")) free.push("brouillon");
  return free;
}

/** Choix suivant : « même pour un brouillon » amène « avant d’envoyer », qui l’emporte en partant. */
export function nextLimits(before: readonly string[], chosen: readonly string[]): string[] {
  if (!chosen.includes("brouillon") || chosen.includes("exterieur")) return [...chosen];
  return before.includes("exterieur") ? chosen.filter((limit) => limit !== "brouillon") : [...chosen, "exterieur"];
}
