/** Sans accent ni majuscule : « Élève » et « eleve » se valent. */
export const fold = (text: string) =>
  text
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();

/** Identifiant tiré d’un libellé (« Jeton Jira » → « jeton-jira ») : minuscules, sans accent, tirets. */
export function slugify(text: string): string {
  return fold(text)
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}
