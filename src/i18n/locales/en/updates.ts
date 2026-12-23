import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en anglais. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Blocked", manual: "Manual", auto: "Automatic" },
  policy: "Policy",
  likeMarketplace: (policy: string) => `Same as the source (${policy.toLowerCase()})`,
  notChanged: "Update policy unchanged",
};
