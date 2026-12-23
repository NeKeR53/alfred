import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en espagnol. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Bloqueada", manual: "Manual", auto: "Automática" },
  policy: "Política",
  likeMarketplace: (policy: string) => `Como la fuente (${policy.toLowerCase()})`,
  notChanged: "Política de actualización sin cambios",
};
