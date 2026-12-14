/** Libellés de la rubrique `updates`, en français : la référence des autres langues (`../<langue>/updates.ts`). */
export const updates = {
  policies: { blocked: "Bloquée", manual: "Manuelle", auto: "Automatique" },
  hints: {
    blocked: "Reste à sa version ; une version plus récente est seulement signalée.",
    manual: "Une mise à jour est signalée et s’applique à la main.",
    auto: "Appliquée dès qu’elle est trouvée, sauf si une fonction change : l’accord est alors demandé.",
  },
  policy: "Politique",
  title: "Politique de mise à jour",
  changePolicy: (name: string) => `Changer la politique de mise à jour de ${name}`,
  /** `policy` : nom de la politique du marketplace (`policies`), mis en minuscules ici. */
  likeMarketplace: (policy: string) => `Comme le marketplace (${policy.toLowerCase()})`,
  notChanged: "Politique de mise à jour inchangée",
};
