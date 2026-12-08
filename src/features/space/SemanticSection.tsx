import { useCallback, useEffect, useState } from "react";
import type { Setting, SettingsSection } from "socle-ui";
import { Alert } from "socle-ui";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { formatSize } from "./BackupsSection";

/** État d’un modèle local téléchargé à la demande (recherche par le sens, décisions). */
export interface LocalModel {
  model: string;
  sizeMb: number;
  status: "ready" | "missing" | "downloading" | "damaged";
  received: number | null;
  total: number | null;
  error: string | null;
  /** Le modèle installé n’a pas pu être chargé (version au format non pris en charge). */
  damaged?: string | null;
  /** Révision installée, en court (`614241f`). */
  revision?: string | null;
  /** Modèle plus ancien qui sert en attendant le téléchargement de `model` (recherche par le sens). */
  current?: string | null;
}

export type SemanticModel = LocalModel;

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Progression d’un téléchargement en cours, ou rien. */
export function downloadProgress(model: LocalModel | undefined): string | undefined {
  return model?.status === "downloading" && model.received !== null && model.total
    ? `${formatSize(model.received)} sur ${formatSize(model.total)}`
    : undefined;
}

/**
 * Lit l’état d’un modèle local, le relit à chaque événement et chaque seconde pendant un téléchargement, et le
 * décrit en une ligne de réglage : la description dit à quoi il sert puis son état, l’action le télécharge. La
 * section n’a que cette ligne ; les Réglages réunissent les lignes des modèles dans « Modèles locaux ».
 */
export function useLocalModelSection({
  id,
  command,
  event,
  title,
  purpose,
  describe,
}: {
  id: string;
  /** Préfixe des commandes : `semantic` donne `semantic.model` et `semantic.download`. */
  command: string;
  event: string;
  /** Ce que le modèle permet : titre de la ligne. */
  title: string;
  /** À quoi il sert, en une phrase, avant son état. */
  purpose: string;
  describe: (model: LocalModel | undefined) => string;
}): SettingsSection {
  const [model, setModel] = useLastKnown<LocalModel | undefined>(`modele/${command}`, undefined);
  const [error, setError] = useState<string>();

  const load = useCallback(async () => {
    try {
      setModel(await invoke<LocalModel>(`${command}.model`));
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [command, setModel]);

  useEffect(() => {
    void load();
    const stops = [onNativeEvent(event, () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop();
    };
  }, [load, event]);

  // Pendant le téléchargement, la progression se relit chaque seconde.
  useEffect(() => {
    if (model?.status !== "downloading") return;
    const timer = setInterval(() => void load(), 1000);
    return () => clearInterval(timer);
  }, [model?.status, load]);

  const download = async () => {
    try {
      setModel(await invoke<LocalModel>(`${command}.download`));
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  const description = `${purpose} ${describe(model)}`;
  const row: Setting =
    model?.status === "ready"
      ? {
          id,
          type: "item",
          label: title,
          description,
          tags: [{ label: "Installé", tone: "success" }],
        }
      : {
          id,
          type: "action",
          label: title,
          description,
          action: {
            id: "download",
            label: model?.status === "damaged" ? "Télécharger à nouveau" : "Télécharger",
            isDisabled: !model || model.status === "downloading",
            onPress: download,
          },
        };

  return {
    id,
    title,
    settings: [row],
    content:
      error || model?.error ? (
        <Alert
          tone="danger"
          title={model?.error ? "Le téléchargement a échoué" : "L’état du modèle n’a pas pu être lu"}
        >
          {model?.error ?? error}
        </Alert>
      ) : undefined,
  };
}

/** Modèle local de la recherche par le sens : téléchargé une fois, avec l’accord de l’utilisateur. */
export function useSemanticSection(): SettingsSection {
  return useLocalModelSection({
    id: "semantic",
    command: "semantic",
    event: "semantic:changed",
    title: "Recherche par le sens",
    purpose: "Retrouve les données des modules par leur sens, même sans les mots exacts.",
    describe: (model) => {
      const progress = downloadProgress(model);
      if (model?.status === "ready")
        return `Installé. Les données des modules s’indexent en arrière-plan.${model.revision ? ` Version ${model.revision}.` : ""}`;
      if (model?.status === "downloading") return `Téléchargement en cours${progress ? ` : ${progress}` : "…"}`;
      if (model?.status === "damaged" && model.damaged) return model.damaged;
      const size = `Environ ${model?.sizeMb ?? 2270} Mo à télécharger une seule fois (${model?.model ?? "BAAI/bge-m3"}, français compris).`;
      if (model?.current)
        return `La recherche utilise ${model.current}. Un modèle plus précis est disponible : ${size} Les données se réindexent ensuite en arrière-plan.`;
      return size;
    },
  });
}
