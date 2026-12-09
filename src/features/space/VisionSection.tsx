import { Check, Download, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection } from "socle-ui";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { formatSize } from "./BackupsSection";

/** Un modèle local de compréhension des images (Qwen-VL). */
export interface VisionLevel {
  id: string;
  label: string;
  repo: string;
  sizeMb: number;
  bytes: number;
  license: string;
  nonCommercial: boolean;
  summary: string;
  installed: boolean;
  revision: string | null;
}

/** État des modèles locaux de compréhension des images (`vision.model`). */
export interface VisionModels {
  /** Le moteur local existe sur ce système (Mac, Windows x64). */
  available: boolean;
  status: "ready" | "missing" | "downloading" | "damaged";
  levels: VisionLevel[];
  current: string | null;
  recommended: string;
  downloading: { level: string; received: number; total: number } | null;
  error: { level: string; message: string } | null;
  damaged: { level: string; message: string } | null;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const icon = (Icon: typeof Check) => <Icon size={16} aria-hidden="true" />;

const TITLE = "Compréhension des images";
const PURPOSE =
  "Décrit les photos, les schémas, les graphiques et les captures d’écran, et répond aux questions sur une image. Les images presque sans texte deviennent cherchables par ce qu’elles montrent.";

/**
 * Modèles locaux de compréhension des images, en lignes de « Modèles locaux » : chacun avec sa taille, sa licence et
 * ce qu’il apporte. Un modèle téléchargé se choisit d’un clic et se supprime ; un autre se télécharge par la source
 * des modèles. Le choix d’un service distant à la place se fait dans les capacités d’IA.
 */
export function useVisionSection(): SettingsSection {
  const [models, setModels] = useLastKnown<VisionModels | undefined>("modele/vision", undefined);
  const [error, setError] = useState<string>();

  const load = useCallback(async () => {
    try {
      setModels(await invoke<VisionModels>("vision.model"));
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setModels]);

  useEffect(() => {
    void load();
    const stops = [onNativeEvent("vision:changed", () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop();
    };
  }, [load]);

  // Pendant un téléchargement, la progression se relit chaque seconde.
  const downloading = models?.downloading?.level;
  useEffect(() => {
    if (!downloading) return;
    const timer = setInterval(() => void load(), 1000);
    return () => clearInterval(timer);
  }, [downloading, load]);

  const run = async (command: string, level: string, failureTitle: string) => {
    try {
      setModels(await invoke<VisionModels>(command, { level }));
    } catch (failure) {
      notify({ title: failureTitle, description: errorMessage(failure), tone: "error" });
    }
  };

  const describe = (level: VisionLevel) => {
    if (models?.downloading?.level === level.id) {
      const { received, total } = models.downloading;
      return `${PURPOSE} Téléchargement : ${formatSize(received)} sur ${formatSize(total)}.`;
    }
    if (models?.error?.level === level.id) return `${PURPOSE} Le téléchargement a échoué : ${models.error.message}`;
    if (models?.damaged?.level === level.id) return `${PURPOSE} ${models.damaged.message}`;
    const version = level.installed && level.revision ? ` Version ${level.revision}.` : "";
    return `${PURPOSE} ${formatSize(level.bytes)} · ${level.summary} Licence ${level.license}.${version}`;
  };

  let settings: Setting[];
  if (!models) {
    settings = [
      { id: "vision", type: "info", label: TITLE, value: error ? `État illisible : ${error}` : "Chargement…" },
    ];
  } else if (!models.available) {
    settings = [
      {
        id: "vision",
        type: "info",
        label: TITLE,
        value: "Pas de modèle local sur ce système : choisissez un service distant dans les capacités d’IA.",
      },
    ];
  } else {
    settings = models.levels.map((level): Setting => {
      const current = models.current === level.id;
      const busy = models.downloading?.level === level.id;
      return {
        id: `vision-${level.id}`,
        type: "item",
        label: `${TITLE} · ${level.label}`,
        description: describe(level),
        tags: current
          ? [{ label: "Utilisé", tone: "success" }]
          : level.installed
            ? [{ label: "Téléchargé", tone: "neutral" }]
            : models.recommended === level.id
              ? [{ label: "Conseillé", tone: "info" }]
              : level.nonCommercial
                ? [{ label: "Non commercial", tone: "warning" }]
                : undefined,
        actions: level.installed
          ? [
              {
                id: "use",
                label: `Utiliser ${level.label}`,
                icon: icon(Check),
                isHidden: current,
                onPress: () => run("vision.use", level.id, "Le modèle n’a pas été choisi"),
              },
              {
                id: "remove",
                label: `Supprimer ${level.label}`,
                icon: icon(Trash2),
                confirm: {
                  title: `Supprimer ${level.label} ?`,
                  message: current
                    ? `Les fichiers (${formatSize(level.bytes)}) sont effacés de cet ordinateur. C’est le modèle utilisé : un autre modèle téléchargé le remplace, sinon les images ne sont plus décrites sur cet ordinateur.`
                    : `Les fichiers (${formatSize(level.bytes)}) sont effacés de cet ordinateur. Ils pourront être téléchargés à nouveau.`,
                  confirmLabel: "Supprimer",
                },
                onPress: () => run("vision.remove", level.id, "Le modèle n’a pas été supprimé"),
              },
            ]
          : [
              {
                id: "download",
                label: `${models.error?.level === level.id ? "Réessayer" : "Télécharger"} ${level.label}`,
                icon: icon(Download),
                isDisabled: Boolean(models.downloading) && !busy,
                onPress: () => run("vision.download", level.id, "Le téléchargement du modèle n’a pas commencé"),
              },
            ],
      };
    });
  }

  return {
    id: "vision",
    title: TITLE,
    settings,
    content:
      models && error ? (
        <Alert tone="danger" title="L’état des modèles n’a pas pu être relu">
          {error}
        </Alert>
      ) : undefined,
  };
}
