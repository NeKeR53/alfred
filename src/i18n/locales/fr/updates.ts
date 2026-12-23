/** Libellés de la rubrique `updates`, en français : la référence des autres langues (`../<langue>/updates.ts`). */
export const updates = {
  policies: { blocked: "Bloquée", manual: "Manuelle", auto: "Automatique" },
  policy: "Politique",
  /** `policy` : nom de la politique du marketplace (`policies`), mis en minuscules ici. */
  likeMarketplace: (policy: string) => `Comme la source (${policy.toLowerCase()})`,
  notChanged: "Politique de mise à jour inchangée",
};
