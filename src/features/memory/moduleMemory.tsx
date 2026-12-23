/**
 * « Envoyer dans la mémoire », dans la page d’un module des Réglages : éteint tant que l’utilisateur ne l’active pas.
 * Seuls les modules qui savent envoyer des fichiers (`memory` de `module.json`) ont cette section. Elle s’affiche tout
 * de suite ; la valeur arrive avec l’état de la mémoire.
 */
import { useCallback, useEffect, useState } from "react";
import type { Setting, SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import type { ModuleSummary } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { openSettings } from "../settings/open";
import { MEMORY_CHANGED, type MemoryOverview, readMemory, updateMemory } from "./api";

export function useModuleMemorySection(module: ModuleSummary | undefined): SettingsSection | null {
  const t = useT().memory.files;
  const [overview, setOverview] = useLastKnown<MemoryOverview | undefined>("memoire/etat", undefined);
  const [failure, setFailure] = useState<string>();
  const declared = Boolean(module?.memory);

  const load = useCallback(async () => {
    try {
      setOverview(await readMemory());
      setFailure(undefined);
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }, [setOverview]);

  useEffect(() => {
    if (!declared) return;
    void load();
    const stops = [onNativeEvent(MEMORY_CHANGED, () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [declared, load]);

  if (!module?.memory) return null;
  const source = overview?.sources.find((candidate) => candidate.id === module.id);
  const on = overview?.settings.files.includes(module.id) ?? false;
  const help = module.memory.help || t.help;
  // L’envoi est activé, mais la mémoire ne garde rien de ce module : le dire, et mener au réglage.
  const waiting = on && source && !source.active && !source.secret;
  const settings: Setting[] = overview
    ? [
        {
          id: "memory-files",
          type: "switch",
          label: t.toggle,
          description: source?.secret ? t.secret : help,
          value: on && !source?.secret,
          isDisabled: source?.secret,
          onChange: async (files) => setOverview(await updateMemory({ module: module.id, files })),
        },
        ...(waiting
          ? [
              {
                id: "memory-off",
                type: "action" as const,
                label: overview.settings.paused ? t.paused : t.off,
                description: t.waiting,
                action: { id: "open-memory", label: t.open, onPress: () => openSettings("memoire") },
              },
            ]
          : []),
      ]
    : [];
  return {
    id: "memory",
    title: t.title,
    description: failure,
    isLoading: !overview && !failure,
    settings,
  };
}
