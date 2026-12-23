/**
 * La mémoire, sur la page d’un module des Réglages : Alfred retient ce qui s’y passe ou non, et garde ses fichiers en
 * mémoire si le module sait en envoyer (`memory` de `module.json`) et que l’utilisateur l’active.
 *
 * Chargement : la dernière valeur connue d’abord, puis `memory.overview`, sur ce poste. Un échec se dit.
 */
import { Brain, FileText } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import type { Setting } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import type { ModuleSummary } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { openSettings } from "../settings/open";
import { MEMORY_CHANGED, type MemoryOverview, readMemory, updateMemory } from "./api";

export function useModuleMemory(module: ModuleSummary | undefined): { settings: Setting[]; error?: string } {
  const t = useT().memory.files;
  const [overview, setOverview] = useLastKnown<MemoryOverview | undefined>("memoire/etat", undefined);
  const [failure, setFailure] = useState<string>();

  const load = useCallback(async () => {
    try {
      setOverview(await readMemory());
      setFailure(undefined);
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }, [setOverview]);

  useEffect(() => {
    void load();
    const stops = [onNativeEvent(MEMORY_CHANGED, () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load]);

  const source = overview?.sources.find((candidate) => candidate.id === module?.id);
  if (!module || !overview || !source) return { settings: [], error: failure };
  const isSecret = Boolean(source.secret);
  const sends = overview.settings.files.includes(module.id) && !isSecret;
  const isWaiting = sends && !source.active;
  return {
    error: failure,
    settings: [
      {
        id: "noted",
        type: "switch",
        label: t.noted,
        ...(isSecret ? { description: t.secret } : {}),
        icon: listIcon(Brain),
        value: source.noted && !isSecret,
        isDisabled: isSecret,
        onChange: async (noted) => setOverview(await updateMemory({ module: module.id, noted })),
      },
      ...(module.memory
        ? [
            {
              id: "memory-files",
              type: "switch" as const,
              label: t.toggle,
              description: module.memory.help || undefined,
              icon: listIcon(FileText),
              value: sends,
              isDisabled: isSecret,
              onChange: async (files: boolean) => setOverview(await updateMemory({ module: module.id, files })),
            },
          ]
        : []),
      // L’envoi est activé, mais la mémoire ne garde rien de ce module : le dire, et mener au réglage.
      ...(isWaiting
        ? [
            {
              id: "memory-off",
              type: "action" as const,
              label: overview.settings.paused ? t.paused : t.off,
              action: { id: "open-memory", label: t.open, onPress: () => openSettings("memoire") },
            },
          ]
        : []),
    ],
  };
}
