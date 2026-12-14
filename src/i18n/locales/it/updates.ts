import type { updates as reference } from "../fr/updates";

/** Libellés de la rubrique `updates` en italien. Mêmes clés et arguments que `../fr/updates.ts`. */
export const updates: typeof reference = {
  policies: { blocked: "Bloccata", manual: "Manuale", auto: "Automatica" },
  hints: {
    blocked: "Resta alla sua versione; una versione più recente viene solo segnalata.",
    manual: "Un aggiornamento viene segnalato e si applica a mano.",
    auto: "Applicato appena trovato, salvo se cambia una funzione: allora viene chiesto il consenso.",
  },
  policy: "Politica",
  title: "Politica di aggiornamento",
  changePolicy: (name: string) => `Cambia la politica di aggiornamento di ${name}`,
  likeMarketplace: (policy: string) => `Come il marketplace (${policy.toLowerCase()})`,
  notChanged: "Politica di aggiornamento invariata",
};
