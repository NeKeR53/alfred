/**
 * Réglages › Modèles › Voir, entendre, chercher : chaque travail de l’IA, ici ou en ligne, puis la place que prennent les
 * modèles et d’où ils viennent.
 *
 * Chargement : les dernières valeurs connues d’abord ; `ai.providers`, `ai.localModels`, `learned.model` et
 * `models.source` se lisent ensemble, sur ce poste. La liste d’un service en ligne ne se lit qu’à la demande.
 */
import {
  AudioLines,
  Captions,
  Download,
  Eraser,
  Laptop,
  ListChecks,
  type LucideIcon,
  PenLine,
  Route,
  ScanEye,
  ScanText,
  TextSearch,
  Users,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Alert, Breakdown, type PlaceSetting, type SettingsSection, useOpenForm } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { formatSize } from "../space/BackupsSection";
import { useModelSourceSections } from "../space/ModelSourceSection";
import { downloadLearnedModel, type LearnedModel, readLearnedModel, removeLocalModel } from "./api";
import { useWorks } from "./works";

/** Les travaux, dans l’ordre de la page. */
const WORKS = [
  ["transcription", Captions],
  ["speech", AudioLines],
  ["diarization", Users],
  ["embeddings", TextSearch],
  ["ocr", ScanText],
  ["vision", ScanEye],
  ["decisions", ListChecks],
  ["llm", PenLine],
] as const satisfies readonly (readonly [string, LucideIcon])[];

/** Parts montrées ; au-delà, les plus petites se regroupent. */
const PARTS = 5;

/** Le modèle qui choisit l’agent d’une demande de la pastille : ici seulement, il se télécharge seul. */
function useLearnedRow(): { row: PlaceSetting; bytes: number } {
  const [learned, setLearned] = useLastKnown<LearnedModel | undefined>("ia/decisions-apprises", undefined);
  const [error, setError] = useState<string>();
  const t = useT();
  const m = t.aiModels;
  const load = useCallback(async () => {
    try {
      setLearned(await readLearnedModel());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setLearned]);
  useEffect(() => {
    void load();
    const stops = [onNativeEvent("learned:changed", () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load]);

  const size = (learned?.sizeMb ?? 0) * 1024 * 1024;
  const failure = learned?.error ? m.downloadFailed(learned.error) : learned?.damaged;
  const download = async () => {
    try {
      setLearned(await downloadLearnedModel());
    } catch (refusal) {
      notify({ title: m.downloadNotStarted, description: errorMessage(refusal), tone: "error" });
    }
  };
  const row: PlaceSetting = {
    id: "work-learned",
    type: "place",
    ...m.works.learned,
    ...(error ? { description: m.learned.readFailed(error) } : failure ? { description: failure } : {}),
    icon: listIcon(Route),
    value: "here",
    places: [{ id: "here", label: m.place.alwaysHere, icon: listIcon(Laptop) }],
    ...(learned?.status === "downloading"
      ? {
          detail: {
            type: "progress",
            value: learned.received ?? 0,
            max: learned.total || undefined,
            text: learned.total
              ? m.place.progress(formatSize(learned.received ?? 0), formatSize(learned.total))
              : m.downloadingNow,
          },
        }
      : learned?.status === "missing" || learned?.status === "damaged"
        ? {
            detail: {
              type: "action",
              action: {
                id: "download",
                label: (failure ? m.place.retry : m.place.download)(formatSize(size)),
                icon: listIcon(Download),
                onPress: download,
              },
            },
          }
        : {}),
  };
  return { row, bytes: learned?.status === "ready" ? size : 0 };
}

export function useSensesSections(): SettingsSection[] {
  const works = useWorks();
  const learned = useLearnedRow();
  const source = useModelSourceSections();
  const openForm = useOpenForm();
  const t = useT();
  const m = t.aiModels;
  const nameOf = (capability: string) => {
    const texts: Partial<Record<string, { label: string }>> = m.works;
    return texts[capability]?.label ?? capability;
  };

  const rows = WORKS.flatMap(([capability, icon]) => {
    const row = works.row(capability, { id: `work-${capability}`, ...m.works[capability], icon: listIcon(icon) });
    return row ? [row] : [];
  });

  const locals = works.locals ?? [];
  const removable = locals.flatMap((local) =>
    [
      ...(local.removable ? local.options.filter((option) => option.installed && option.id !== local.current) : []),
      ...(local.former ?? []),
    ]
      .filter((option) => option.bytes > 0)
      .map((option) => ({ capability: local.capability, option })),
  );
  const parts = [
    ...locals.flatMap((local) =>
      [...local.options, ...(local.former ?? [])]
        .filter((option) => option.installed && option.bytes > 0)
        .map((option) => ({
          id: `${local.capability}/${option.id}`,
          label: `${nameOf(local.capability)} · ${option.label}`,
          value: option.bytes,
        })),
    ),
    ...(learned.bytes ? [{ id: "learned", label: m.works.learned.label, value: learned.bytes }] : []),
  ].sort((a, b) => b.value - a.value);
  const total = parts.reduce((sum, part) => sum + part.value, 0);
  const rest = parts.slice(PARTS);
  const shown =
    rest.length > 1
      ? [
          ...parts.slice(0, PARTS),
          { id: "rest", label: m.disk.others, value: rest.reduce((sum, part) => sum + part.value, 0) },
        ]
      : parts;

  const free = async () => {
    try {
      const values = await openForm({
        title: m.free.title,
        description: m.free.description,
        submitLabel: m.free.submit,
        fields: [
          {
            name: "models",
            type: "checkboxGroup",
            label: m.free.field,
            isRequired: true,
            options: removable.map(({ capability, option }) => ({
              value: `${capability}/${option.id}`,
              label: `${option.label} · ${formatSize(option.bytes)}`,
              description: nameOf(capability),
            })),
          },
        ],
        onSubmit: async (entered) => {
          for (const value of entered.models as string[]) {
            const [capability, ...id] = value.split("/");
            await removeLocalModel(capability, id.join("/"));
          }
        },
      });
      if (values) notify({ title: m.free.done, tone: "success" });
    } catch (error) {
      notify({ title: m.downloads.notRemoved, description: errorMessage(error), tone: "error" });
    }
    void works.reload();
  };

  const problem = works.error
    ? { title: m.readFailed, text: works.error }
    : works.localsError
      ? { title: m.localStateFailed, text: works.localsError }
      : undefined;

  return [
    ...(problem
      ? [
          {
            id: "problem",
            content: (
              <Alert
                tone="warning"
                title={problem.title}
                action={{ label: t.common.retry, onPress: () => void works.reload() }}
              >
                {problem.text}
              </Alert>
            ),
          },
        ]
      : []),
    { id: "works", isLoading: works.isLoading, settings: works.isLoading ? [] : [...rows, learned.row] },
    ...(shown.length
      ? [
          {
            id: "disk",
            title: m.disk.title(formatSize(total)),
            actions: removable.length
              ? [{ id: "free", label: m.downloads.free, icon: listIcon(Eraser), onPress: free }]
              : [],
            content: <Breakdown type="bytes" label={m.disk.title(formatSize(total))} items={shown} />,
          },
        ]
      : []),
    ...source,
  ];
}
