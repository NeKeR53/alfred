/**
 * Le code des rubriques se charge à l’ouverture des Réglages. Dans les tests, sa première lecture compile chaque
 * fichier : elle dépend de la charge du poste, pas d’Alfred. À appeler dans un `beforeAll`.
 */
import { settingsTabs } from "../../src/features/settings/tabs";

export async function compileRubrics() {
  await import("../../src/shell/SettingsModal");
  await Promise.all(settingsTabs.flatMap((tab) => tab.tabs?.map((one) => one.load()) ?? tab.load?.() ?? []));
}
