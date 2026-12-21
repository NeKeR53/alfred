/**
 * Réglages › Mémoire : l’interrupteur global, la pause, le dossier, le réglage de chaque module (comme partout,
 * toujours, jamais), la conservation des textes bruts et le modèle propre à la consolidation. Tout s’applique tout de
 * suite. L’état s’affiche d’abord tel qu’il était, puis se met à jour ; rien n’attend la boucle de fond.
 */
import { useCallback, useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent, pickFolder } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { readModuleProviders } from "../aiModels/api";
import { configureModule } from "../aiModels/configure";
import { openSettings } from "../settings/open";
import {
  consolidateMemory,
  describeMemory,
  describeMemoryModel,
  forgetMemory,
  MEMORY_CHANGED,
  MEMORY_SCOPE,
  type MemoryMode,
  type MemoryModel,
  type MemoryOverview,
  type MemoryPatch,
  readMemory,
  readMemoryModel,
  updateMemory,
} from "./api";

const RAW_DAYS = [30, 90, 180, 365];

/** Date et heure courtes d’un horodatage ISO, ou rien. */
function when(value: string | null): string | null {
  if (!value) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleString(intlLocale(), { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" });
}

function statusLine(overview: MemoryOverview): string {
  const { status } = overview;
  const t = messages().memory.status;
  if (status.consolidating) return t.consolidating;
  if (status.indexing) return t.indexing;
  const parts = [t.files(status.files)];
  const consolidated = when(status.consolidatedAt);
  if (consolidated) parts.push(t.consolidatedAt(consolidated));
  return `${parts.join(", ")}.`;
}

/** L’état de la mémoire, relu à chaque changement annoncé par le cœur. */
export function useMemory() {
  const [overview, setOverview] = useLastKnown<MemoryOverview | undefined>("memoire/etat", undefined);
  const [model, setModel] = useLastKnown<MemoryModel | undefined>("memoire/modele", undefined);
  const [error, setError] = useState<string>();
  const [modelError, setModelError] = useState<string>();

  const load = useCallback(async () => {
    try {
      setOverview(await readMemory());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setOverview]);

  const loadModel = useCallback(async () => {
    try {
      setModel(await readMemoryModel());
      setModelError(undefined);
    } catch (failure) {
      // Le dernier modèle connu reste affiché ; la ligne dit que la lecture a échoué.
      setModelError(errorMessage(failure));
    }
  }, [setModel]);

  useEffect(() => {
    void load();
    void loadModel();
    const stops = [
      onNativeEvent(MEMORY_CHANGED, () => void load()),
      onNativeEvent("ai:providers", () => void loadModel()),
      onCoreCatchUp(load),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load, loadModel]);

  /** Applique un réglage ; l’écran suit la réponse du cœur. Rejette si le cœur refuse (la valeur revient). */
  const update = async (patch: MemoryPatch) => {
    setOverview(await updateMemory(patch));
  };

  return { overview, model, modelError, setModel, error, update, reload: load };
}

/**
 * Choisir le modèle de la consolidation, dans la modale commune des modèles d’IA (comme un module : la mémoire suit
 * le modèle de langage, ou garde le sien). Sert à l’accueil ; les Réglages renvoient à « Modèles d’IA ».
 */
export function useEditMemoryModel(_model: MemoryModel | undefined, onSaved: (model: MemoryModel) => void) {
  const openForm = useOpenForm();
  return async () => {
    const attempt = async () => {
      const modules = await readModuleProviders();
      const memory = modules.find((module) => module.module === MEMORY_SCOPE);
      const step = memory?.steps[0];
      if (!memory || !step) throw new Error(messages().memory.modelSettingUnreadable);
      await configureModule(openForm, step, memory.name, undefined);
      onSaved(await readMemoryModel());
    };
    await attempt().catch((failure) => {
      notify({
        title: messages().memory.modelNotChanged,
        description: errorMessage(failure),
        tone: "error",
      });
    });
  };
}

export function useMemorySections(): SettingsSection[] {
  const { overview, model, modelError, error, update } = useMemory();
  const openForm = useOpenForm();
  const t = useT();
  const m = t.memory;

  if (error && !overview) {
    return [
      {
        id: "memory",
        content: (
          <Alert announce tone="danger" title={m.readFailed}>
            {error}
          </Alert>
        ),
      },
    ];
  }

  const settings = overview?.settings;
  const sources = overview?.sources ?? [];
  const customFolder = Boolean(settings?.folder);

  const chooseFolder = async () => {
    const path = await pickFolder(m.folderPick);
    if (!path) return;
    try {
      await update({ folder: path });
    } catch (failure) {
      notify({ title: m.folderNotChanged, description: errorMessage(failure), tone: "error" });
    }
  };

  const reveal = async () => {
    const attempt = async () => {
      await invoke("files.reveal", { path: overview?.folder });
    };
    await attempt().catch((failure) => {
      notify({ title: m.folderNotShown, description: errorMessage(failure), tone: "error" });
    });
  };

  const consolidate = async () => {
    try {
      await consolidateMemory();
      notify({ title: m.consolidateStarted, description: m.consolidateBackground, tone: "success" });
    } catch (failure) {
      notify({ title: m.consolidateFailed, description: errorMessage(failure), tone: "error" });
    }
  };

  const testModel = async () => {
    const attempt = async () => {
      const result = await invoke<{ ok: boolean; message: string }>("ai.testProvider", {
        capability: "llm",
        module: MEMORY_SCOPE,
      });
      notify({
        title: result.ok ? m.testOk : m.testUnexpected,
        description: result.message,
        tone: result.ok ? "success" : "error",
      });
    };
    await attempt().catch((failure) => {
      notify({ title: m.testFailed, description: errorMessage(failure), tone: "error" });
    });
  };

  const forgetModule = async () => {
    await openForm({
      title: m.forgetTitle,
      description: m.forgetDescription,
      submitLabel: m.forgetSubmit,
      initialValues: { module: null },
      fields: [
        {
          name: "module",
          type: "select",
          label: m.forgetModule,
          isRequired: true,
          options: sources.map((source) => ({ id: source.id, label: source.name })),
        },
      ],
      onSubmit: async (values) => {
        const module = String(values.module ?? "");
        const result = await forgetMemory({ module });
        const name = sources.find((source) => source.id === module)?.name ?? module;
        notify({
          title: m.forgotten(name),
          description: m.removed(result.removed),
          tone: "success",
        });
      },
    });
  };

  const status = overview?.status;
  const statusTag = !status
    ? undefined
    : status.error
      ? { label: m.tags.error, tone: "danger" as const }
      : status.consolidating || status.indexing
        ? { label: m.tags.running, tone: "pending" as const }
        : { label: m.tags.upToDate, tone: "success" as const };

  const main: Setting[] = settings
    ? [
        {
          id: "enabled",
          type: "switch",
          label: m.enabled,
          description: m.enabledDescription,
          value: settings.enabled,
          onChange: (enabled) => update({ enabled }),
        },
        {
          id: "paused",
          type: "switch",
          label: m.paused,
          description: m.pausedDescription,
          value: settings.paused,
          onChange: (paused) => update({ paused }),
        },
        {
          id: "folder",
          type: "item",
          label: m.folder,
          description: overview.folder,
          actions: [
            {
              id: "open",
              label: m.showFolder,
              isDisabled: !overview.folderExists,
              onPress: () => void reveal(),
            },
            { id: "change", label: m.changeFolder, onPress: () => void chooseFolder() },
            ...(customFolder
              ? [{ id: "default", label: m.defaultFolder, onPress: () => void update({ folder: null }) }]
              : []),
          ],
        },
        {
          id: "rawDays",
          type: "select",
          label: m.rawDays,
          description: m.rawDaysDescription,
          value: String(settings.rawDays),
          options: [
            ...RAW_DAYS.map((days) => ({ id: String(days), label: m.days(days) })),
            ...(RAW_DAYS.includes(settings.rawDays)
              ? []
              : [{ id: String(settings.rawDays), label: m.days(settings.rawDays) }]),
          ],
          onChange: (days) => (days ? update({ rawDays: Number(days) }) : undefined),
        },
        {
          id: "status",
          type: "item",
          label: m.state,
          description: status?.error ? status.error : statusLine(overview),
          tags: statusTag ? [statusTag] : undefined,
          actions: [{ id: "consolidate", label: m.consolidateNow, onPress: () => void consolidate() }],
        },
      ]
    : [];

  const inherited = settings?.enabled ? m.modes.inheritedOn : m.modes.inheritedOff;
  const modeOptions = [
    { id: "herite", label: inherited },
    { id: "toujours", label: m.modes.always },
    { id: "jamais", label: m.modes.never },
  ];
  const perSource: Setting[] = sources.map((source) => ({
    id: `source-${source.id}`,
    type: "select",
    label: source.name,
    description: source.active ? m.sourceActive : m.sourceInactive,
    value: source.mode,
    options: modeOptions,
    onChange: (mode) => (mode ? update({ module: source.id, mode: mode as MemoryMode }) : undefined),
  }));

  return [
    {
      id: "memory",
      title: m.title,
      description: overview ? `${describeMemory(overview)} ${m.description}` : m.description,
      isLoading: !overview,
      statusColumn: true,
      settings: main,
      content:
        status?.writerError || status?.semanticError ? (
          <Alert tone="warning" title={m.limitTitle}>
            {status.writerError
              ? m.writerFailed(status.writerError)
              : m.semanticUnavailable(status.semanticError ?? "")}
          </Alert>
        ) : undefined,
    },
    {
      id: "memory-sources",
      advanced: true,
      title: m.sourcesTitle,
      description: m.sourcesDescription,
      isLoading: !overview,
      settings: perSource,
      emptyMessage: m.sourcesEmpty,
      actions: [{ id: "forget", label: m.forgetAction, onPress: () => void forgetModule() }],
    },
    {
      id: "memory-model",
      advanced: true,
      title: m.consolidationTitle,
      description: m.consolidationDescription,
      statusColumn: true,
      settings: [
        {
          id: "model",
          type: "item",
          label: m.model,
          description: modelError
            ? `${describeMemoryModel(model)} ${m.modelReloadFailed(modelError)}`
            : describeMemoryModel(model),
          tags: model
            ? [model.ready ? { label: m.tags.ready, tone: "success" } : { label: m.tags.noWriting, tone: "warning" }]
            : undefined,
          actions: [
            { id: "edit", label: m.editInAiModels, onPress: () => openSettings("ai-models") },
            ...(model?.ready ? [{ id: "test", label: m.test, onPress: () => void testModel() }] : []),
          ],
        },
      ],
    },
  ];
}
