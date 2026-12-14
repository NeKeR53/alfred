/**
 * Rubrique « À faire », en tête des Réglages : ce qui manque pour que tout marche, chaque ligne avec son bouton.
 * Modules à terminer (reprendre la mise en route), mises à jour à faire, partages en échec. Les données sont celles
 * de la page Plugins (`modules.overview`), lues en fond si elle ne les a pas encore lues ; une lecture en échec se
 * dit, elle n’est jamais prise pour « Tout est prêt ».
 */
import { useEffect } from "react";
import type { Setting, SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { openModules } from "../modules/page/open";
import { type ModuleOverview, useModules } from "../modules/store";
import { openOnboarding } from "../setup/Onboarding";

/** Lignes « À faire », dans l’ordre : terminer un module, le mettre à jour, réparer un partage. */
export function todoRows(
  modules: readonly ModuleOverview[],
  t: ReturnType<typeof useT>["settings"]["todo"],
): Setting[] {
  const visible = modules.filter((module) => !module.hidden);
  return [
    ...visible
      .filter((module) => !module.setup.ready)
      .map(
        (module): Setting => ({
          id: `setup:${module.module}`,
          type: "item",
          label: t.finish(module.name),
          description: t.steps(module.setup.left, module.setup.total),
          actions: [{ id: "resume", label: t.resume, onPress: () => openOnboarding(module.module, "resume") }],
        }),
      ),
    ...visible
      .filter((module) => module.update?.available && !module.update.pinned && !module.update.blocked)
      .map(
        (module): Setting => ({
          id: `update:${module.module}`,
          type: "item",
          label: t.update(module.name),
          description: t.version(module.update?.available ?? ""),
          actions: [{ id: "see", label: t.see, onPress: () => openModules({ module: module.module }) }],
        }),
      ),
    ...visible
      .filter((module) => module.share?.lastError)
      .map(
        (module): Setting => ({
          id: `share:${module.module}`,
          type: "item",
          label: t.share(module.name),
          description: module.share?.lastError ?? "",
          actions: [{ id: "see", label: t.see, onPress: () => openModules({ module: module.module }) }],
        }),
      ),
  ];
}

export function useTodoSections(): SettingsSection[] {
  const t = useT().settings.todo;
  const overview = useModules((state) => state.overview);
  const failure = useModules((state) => state.failures.overview);
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);
  return [
    {
      id: "todo",
      description: t.description,
      isLoading: overview === undefined && failure === undefined,
      emptyMessage: failure && !overview ? `${t.readFailed} : ${failure}` : t.empty,
      settings: overview ? todoRows(overview, t) : [],
    },
  ];
}
