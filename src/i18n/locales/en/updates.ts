import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en anglais. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Blocked", manual: "Manual", auto: "Automatic" },
  hints: {
    blocked: "Stays on its version; a newer version is only reported.",
    manual: "An update is reported and applied by hand.",
    auto: "Applied as soon as it is found, unless a function changes: approval is then requested.",
  },
  policy: "Policy",
  title: "Update policy",
  changePolicy: (name: string) => `Change the update policy of ${name}`,
  likeMarketplace: (policy: string) => `Same as the marketplace (${policy.toLowerCase()})`,
  notChanged: "Update policy unchanged",
};
