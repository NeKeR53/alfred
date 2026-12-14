/**
 * Pages qui se servent d’un compte, dans sa fiche : un compte est créé une fois par service, et plusieurs pages ou
 * onglets peuvent l’utiliser. Le choix se fait page par page (Réglages → Modules, fiche du module) ; ici, on le lit.
 */
import type { SettingsSection } from "socle-ui";
import { messages } from "../../i18n";
import { Text } from "../../kit";
import type { Snapshot } from "../../lib/types";
import type { ClientInstanceItem, ClientItem } from "./api";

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

/** Section « Pages de ce compte » sous le formulaire du compte ; `null` pour un service à une seule adresse. */
export function accountPagesSection(
  snapshot: Snapshot | null | undefined,
  client: ClientItem,
  instance: Pick<ClientInstanceItem, "id">,
): SettingsSection | null {
  if (client.simple) return null;
  const t = messages().clients;
  return {
    id: "account-pages",
    title: t.pagesTitle,
    description: t.pagesDescription,
    content: <Text tone="muted">{usageSentence(accountUsers(snapshot, client.id, instance.id))}</Text>,
  };
}
