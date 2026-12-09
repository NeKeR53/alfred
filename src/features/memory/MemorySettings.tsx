/**
 * Réglages › Mémoire : l’interrupteur global, la pause, le dossier, le réglage de chaque module (comme partout,
 * toujours, jamais), la conservation des textes bruts et le modèle propre à la consolidation. Tout s’applique tout de
 * suite. L’état s’affiche d’abord tel qu’il était, puis se met à jour ; rien n’attend la boucle de fond.
 */
import { useCallback, useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { invoke, onNativeEvent, pickFolder } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { choiceArgs, providerFields } from "../space/AiProvidersSection";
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
  saveMemoryModel,
  updateMemory,
} from "./api";

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const RAW_DAYS = [30, 90, 180, 365];

/** Date et heure courtes d’un horodatage ISO, ou rien. */
function when(value: string | null): string | null {
  if (!value) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleString("fr-FR", { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" });
}

function statusLine(overview: MemoryOverview): string {
  const { status } = overview;
  if (status.consolidating) return "Consolidation en cours…";
  if (status.indexing) return "Mise à jour de l’index…";
  const parts = [`${status.files} ${status.files > 1 ? "fichiers" : "fichier"}`];
  const consolidated = when(status.consolidatedAt);
  if (consolidated) parts.push(`dernière consolidation le ${consolidated}`);
  return `${parts.join(", ")}.`;
}

/** L’état de la mémoire, relu à chaque changement annoncé par le cœur. */
export function useMemory() {
  const [overview, setOverview] = useLastKnown<MemoryOverview | undefined>("memoire/etat", undefined);
  const [model, setModel] = useLastKnown<MemoryModel | undefined>("memoire/modele", undefined);
  const [error, setError] = useState<string>();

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
    } catch {
      // Le modèle reste tel qu’il était affiché ; « Tester » dira ce qui ne va pas.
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

  return { overview, model, setModel, error, update, reload: load };
}

/** Choisir le modèle de la consolidation : « Automatique » (le modèle de langage d’Alfred) ou son propre service. */
export function useEditMemoryModel(model: MemoryModel | undefined, onSaved: (model: MemoryModel) => void) {
  const openForm = useOpenForm();
  return async () => {
    await openForm({
      title: "Modèle de consolidation",
      description:
        "Il rédige les synthèses et met à jour les fiches. Un modèle rapide et peu cher suffit ; il reçoit des extraits de votre mémoire.",
      submitLabel: "Enregistrer",
      initialValues: {
        mode: model?.mode === "remote" ? "remote" : "auto",
        baseUrl: model?.baseUrl ?? "",
        model: model?.model ?? "",
        key: "",
      },
      fields: providerFields({
        serviceName: model?.service ?? null,
        // Pas de modèle de langage sur cet ordinateur pour l’instant.
        localAvailable: false,
        hasKey: model?.hasKey ?? false,
        speech: false,
      }),
      onSubmit: async (values) => {
        const args = choiceArgs(values);
        if (values.mode === "remote") {
          const result = await invoke<{ ok: boolean; message: string }>("ai.testProvider", {
            capability: "llm",
            module: MEMORY_SCOPE,
            mode: "remote",
            baseUrl: args.remote?.baseUrl,
            model: args.remote?.model,
            key: args.key,
          });
          if (!result.ok) throw new Error(result.message);
        }
        onSaved(await saveMemoryModel(args));
        notify({ title: "Modèle de consolidation enregistré", tone: "success" });
      },
    });
  };
}

export function useMemorySections(): SettingsSection[] {
  const { overview, model, setModel, error, update } = useMemory();
  const openForm = useOpenForm();
  const editModel = useEditMemoryModel(model, setModel);

  if (error && !overview) {
    return [
      {
        id: "memory",
        content: (
          <Alert announce tone="danger" title="La mémoire n’a pas pu être lue">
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
    const path = await pickFolder("Dossier de la mémoire");
    if (!path) return;
    try {
      await update({ folder: path });
    } catch (failure) {
      notify({ title: "Le dossier n’a pas été changé", description: errorMessage(failure), tone: "error" });
    }
  };

  const reveal = async () => {
    try {
      await invoke("files.reveal", { path: overview?.folder });
    } catch (failure) {
      notify({ title: "Le dossier n’a pas pu être affiché", description: errorMessage(failure), tone: "error" });
    }
  };

  const consolidate = async () => {
    try {
      await consolidateMemory();
      notify({ title: "Consolidation lancée", description: "Elle se fait en arrière-plan.", tone: "success" });
    } catch (failure) {
      notify({ title: "La consolidation n’a pas pu être lancée", description: errorMessage(failure), tone: "error" });
    }
  };

  const testModel = async () => {
    try {
      const result = await invoke<{ ok: boolean; message: string }>("ai.testProvider", {
        capability: "llm",
        module: MEMORY_SCOPE,
      });
      notify({
        title: result.ok ? "Modèle joint" : "Le modèle ne répond pas comme attendu",
        description: result.message,
        tone: result.ok ? "success" : "error",
      });
    } catch (failure) {
      notify({ title: "Essai impossible", description: errorMessage(failure), tone: "error" });
    }
  };

  const forgetModule = async () => {
    await openForm({
      title: "Oublier un module",
      description:
        "Efface de la mémoire tout ce que ce module a noté : ses événements et ses lignes du journal. Les synthèses seront refaites. C’est définitif.",
      submitLabel: "Oublier",
      initialValues: { module: null },
      fields: [
        {
          name: "module",
          type: "select",
          label: "Module",
          isRequired: true,
          options: sources.map((source) => ({ id: source.id, label: source.name })),
        },
      ],
      onSubmit: async (values) => {
        const module = String(values.module ?? "");
        const result = await forgetMemory({ module });
        const name = sources.find((source) => source.id === module)?.name ?? module;
        notify({
          title: `${name} : oublié`,
          description: `${result.removed} ${result.removed > 1 ? "événements effacés" : "événement effacé"}.`,
          tone: "success",
        });
      },
    });
  };

  const status = overview?.status;
  const statusTag = !status
    ? undefined
    : status.error
      ? { label: "Erreur", tone: "danger" as const }
      : status.consolidating || status.indexing
        ? { label: "En cours", tone: "pending" as const }
        : { label: "À jour", tone: "success" as const };

  const main: Setting[] = settings
    ? [
        {
          id: "enabled",
          type: "switch",
          label: "Mémoire activée",
          description: "Partout, sauf les modules réglés sur « Jamais ».",
          value: settings.enabled,
          onChange: (enabled) => update({ enabled }),
        },
        {
          id: "paused",
          type: "switch",
          label: "Pause mémoire",
          description: "Coupe tout, quels que soient les réglages, jusqu’à la reprise.",
          value: settings.paused,
          onChange: (paused) => update({ paused }),
        },
        {
          id: "folder",
          type: "item",
          label: "Dossier",
          description: overview.folder,
          actions: [
            {
              id: "open",
              label: "Afficher le dossier",
              isDisabled: !overview.folderExists,
              onPress: () => void reveal(),
            },
            { id: "change", label: "Changer…", onPress: () => void chooseFolder() },
            ...(customFolder
              ? [{ id: "default", label: "Dossier par défaut", onPress: () => void update({ folder: null }) }]
              : []),
          ],
        },
        {
          id: "rawDays",
          type: "select",
          label: "Textes bruts",
          description: "Transcriptions et textes lus, effacés après ce délai ; les résumés restent.",
          value: String(settings.rawDays),
          options: [
            ...RAW_DAYS.map((days) => ({ id: String(days), label: `${days} jours` })),
            ...(RAW_DAYS.includes(settings.rawDays)
              ? []
              : [{ id: String(settings.rawDays), label: `${settings.rawDays} jours` }]),
          ],
          onChange: (days) => (days ? update({ rawDays: Number(days) }) : undefined),
        },
        {
          id: "status",
          type: "item",
          label: "État",
          description: status?.error ? status.error : statusLine(overview),
          tags: statusTag ? [statusTag] : undefined,
          actions: [{ id: "consolidate", label: "Consolider maintenant", onPress: () => void consolidate() }],
        },
      ]
    : [];

  const inherited = settings?.enabled ? "Comme partout (activée)" : "Comme partout (désactivée)";
  const modeOptions = [
    { id: "herite", label: inherited },
    { id: "toujours", label: "Toujours" },
    { id: "jamais", label: "Jamais" },
  ];
  const perSource: Setting[] = sources.map((source) => ({
    id: `source-${source.id}`,
    type: "select",
    label: source.name,
    description: source.active ? "Noté en ce moment." : "Rien n’est noté.",
    value: source.mode,
    options: modeOptions,
    onChange: (mode) => (mode ? update({ module: source.id, mode: mode as MemoryMode }) : undefined),
  }));

  return [
    {
      id: "memory",
      title: "Mémoire",
      description: overview
        ? `${describeMemory(overview)} Je note ce que vous faites ici (réunions, comptes rendus, documents) dans des fichiers à vous, pour m’en souvenir plus tard.`
        : "Je note ce que vous faites ici (réunions, comptes rendus, documents) dans des fichiers à vous, pour m’en souvenir plus tard.",
      isLoading: !overview,
      settings: main,
      content:
        status?.writerError || status?.semanticError ? (
          <Alert tone="warning" title="La mémoire fonctionne, avec une limite">
            {status.writerError
              ? `Le modèle de consolidation a échoué : ${status.writerError} Les synthèses ont été écrites sans rédaction.`
              : `La recherche par le sens est indisponible : ${status.semanticError} La recherche par mots-clés fonctionne.`}
          </Alert>
        ) : undefined,
    },
    {
      id: "memory-sources",
      title: "Par module",
      description: "Chaque module suit le réglage global, ou garde le sien : toujours noté, ou jamais.",
      isLoading: !overview,
      settings: perSource,
      emptyMessage: "Aucun module dans cet espace de travail.",
      actions: [{ id: "forget", label: "Oublier un module…", onPress: () => void forgetModule() }],
    },
    {
      id: "memory-model",
      title: "Consolidation",
      description:
        "Une fois par jour, au démarrage puis toutes les heures, je range les journées passées : synthèses, décisions, actions et fiches des personnes et des projets.",
      statusColumn: true,
      settings: [
        {
          id: "model",
          type: "item",
          label: "Modèle de consolidation",
          description: describeMemoryModel(model),
          tags: model
            ? [model.ready ? { label: "Prêt", tone: "success" } : { label: "Sans rédaction", tone: "warning" }]
            : undefined,
          actions: [
            { id: "edit", label: "Modifier…", onPress: () => void editModel() },
            ...(model?.ready ? [{ id: "test", label: "Tester", onPress: () => void testModel() }] : []),
          ],
        },
      ],
    },
  ];
}
