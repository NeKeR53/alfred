import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en allemand. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Blockiert", manual: "Manuell", auto: "Automatisch" },
  hints: {
    blocked: "Bleibt auf seiner Version; eine neuere Version wird nur gemeldet.",
    manual: "Ein Update wird gemeldet und von Hand angewendet.",
    auto: "Wird angewendet, sobald es gefunden wird, außer wenn sich eine Funktion ändert: Dann wird die Zustimmung eingeholt.",
  },
  policy: "Richtlinie",
  title: "Update-Richtlinie",
  changePolicy: (name: string) => `Update-Richtlinie von ${name} ändern`,
  likeMarketplace: (policy: string) => `Wie der Marketplace (${policy.toLowerCase()})`,
  notChanged: "Update-Richtlinie unverändert",
};
