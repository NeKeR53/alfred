import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en espagnol. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Bloqueada", manual: "Manual", auto: "Automática" },
  hints: {
    blocked: "Se queda en su versión; una versión más reciente solo se señala.",
    manual: "Una actualización se señala y se aplica a mano.",
    auto: "Se aplica en cuanto se encuentra, salvo si cambia una función: entonces se pide la aprobación.",
  },
  policy: "Política",
  title: "Política de actualización",
  changePolicy: (name: string) => `Cambiar la política de actualización de ${name}`,
  likeMarketplace: (policy: string) => `Como el marketplace (${policy.toLowerCase()})`,
  notChanged: "Política de actualización sin cambios",
};
