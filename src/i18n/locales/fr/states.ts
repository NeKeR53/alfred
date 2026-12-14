/** Libellés de la rubrique `states`, en français : la référence des autres langues (`../<langue>/states.ts`). */
export const states = {
  seconds: (count: number) => `${count} s`,
  minutes: (count: number) => `${count} min`,
  hours: (count: number) => `${count} h`,
  days: (count: number) => `${count} ${count > 1 ? "jours" : "jour"}`,
  providerDefault: (duration: string) => `Défaut du fournisseur (${duration})`,
};
