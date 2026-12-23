import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en allemand. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Blockiert", manual: "Manuell", auto: "Automatisch" },
  policy: "Richtlinie",
  likeMarketplace: (policy: string) => `Wie die Quelle (${policy.toLowerCase()})`,
  notChanged: "Update-Richtlinie unverändert",
};
