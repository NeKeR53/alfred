/** Pages qui se servent d’un compte, dites dans sa fenêtre (Réglages › Comptes). */
import { messages } from "../../i18n";
import type { Snapshot } from "../../lib/types";

/** Noms des onglets qui se servent du compte : « Prefect », ou « Prefect › Recette » dans une page à onglets. */
export function accountUsers(snapshot: Snapshot | null | undefined, client: string, instance: string): string[] {
  const references = snapshot?.accountUsage?.[`${client}/${instance}`] ?? [];
  const t = messages().clients;
  const names: string[] = [];
  for (const section of snapshot?.sections ?? []) {
    for (const page of section.pages) {
      if (!references.includes(page.reference)) continue;
      names.push(section.pages.length > 1 ? t.tabName(section.label, page.title) : t.pageName(section.label));
    }
  }
  return names;
}

/** « Utilisé par « Prefect » et « Prefect Recette ». », ou que personne ne s’en sert. */
export function usageSentence(names: string[]): string {
  const t = messages().clients;
  if (names.length === 0) return t.noPage;
  const list = names.length > 1 ? `${names.slice(0, -1).join(", ")}${t.and}${names[names.length - 1]}` : names[0];
  return t.usedBy(list ?? "");
}
