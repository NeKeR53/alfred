import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en italien. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Bloccata", manual: "Manuale", auto: "Automatica" },
  policy: "Politica",
  likeMarketplace: (policy: string) => `Come la fonte (${policy.toLowerCase()})`,
  notChanged: "Politica di aggiornamento invariata",
};
