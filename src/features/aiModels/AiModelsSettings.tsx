import { AudioLines, Brain, Eye, type FileText, MessageSquare, ScanText, Search, Users, Volume2 } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useState } from "react";
import { Alert, type Hue, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { openModuleSettings } from "../settings/open";
import type { AiSetupStep } from "../setup/api";
import { formatSize } from "../space/BackupsSection";
import {
  type AiProviders,
  downloadLearnedModel,
  downloadLocalModel,
  type FeatureStatus,
  type LearnedModel,
  type LocalModels,
  type ModuleProviders,
  providerName,
  readLearnedModel,
  readLocalModels,
  readModuleProviders,
  readProviders,
  removeLocalModel,
  testProvider,
} from "./api";
import {
  chosenLocal,
  configureDefault,
  configureFeature,
  configureModule,
  describeDefault,
  describeRecommended,
} from "./configure";

/** Les fonctionnalités, dans l’ordre de la page, avec leur nom simple. */
const CAPABILITIES = [
  "embeddings",
  "ocr",
  "vision",
  "decisions",
  "transcription",
  "diarization",
  "speech",
  "llm",
] as const;

/** Tuile de chaque fonctionnalité : une icône et une teinte du socle (D-676), pour la reconnaître d’un coup d’œil. */
const FEATURE_TILES: Record<(typeof CAPABILITIES)[number], { icon: typeof FileText; hue: Hue }> = {
  embeddings: { icon: Search, hue: "blue" },
  ocr: { icon: ScanText, hue: "teal" },
  vision: { icon: Eye, hue: "violet" },
  decisions: { icon: Brain, hue: "pink" },
  transcription: { icon: AudioLines, hue: "orange" },
  diarization: { icon: Users, hue: "red" },
  speech: { icon: Volume2, hue: "green" },
  llm: { icon: MessageSquare, hue: "steel" },
};

function featureTile(capability: string): { icon?: ReactNode; hue?: Hue } {
  const tile = FEATURE_TILES[capability as (typeof CAPABILITIES)[number]];
  if (!tile) return {};
  const Icon = tile.icon;
  return { icon: <Icon size={16} aria-hidden="true" />, hue: tile.hue };
}

function features(t: AlfredMessages): { capability: string; label: string }[] {
  return CAPABILITIES.map((capability) => ({ capability, label: t.aiModels.features[capability] }));
}

/** Ce qui annonce un changement d’un modèle ou d’un réglage. */
const EVENTS = [
  "ai:providers",
  "ai:secret",
  "ai:local",
  "semantic:changed",
  "ocr:changed",
  "decisions:changed",
  "vision:changed",
  "voice:whisper",
  "voice:qwen",
];

type Tag = NonNullable<Extract<Setting, { type: "item" }>["tags"]>[number];

/** L’avancement d’un téléchargement, en une phrase. */
function progress(local: LocalModels | undefined): string | null {
  const download = local?.downloading;
  if (!download) return null;
  const t = messages().aiModels;
  return download.total ? t.progress(formatSize(download.received), formatSize(download.total)) : t.downloadingNow;
}

/**
 * L’API choisie pour la fonctionnalité n’est pas complète. Jamais vrai quand elle tourne sur cet ordinateur : par son
 * propre réglage, ou parce qu’elle suit un réglage par défaut qui est cet ordinateur.
 */
function apiIncomplete(feature: FeatureStatus, providers: AiProviders | undefined): boolean {
  if (feature.complete || feature.mode === "local") return false;
  return !(feature.mode === "default" && providers?.default.effective === "local");
}

/** Une fonctionnalité en une phrase : ce qui tourne, et pourquoi. */
function describeFeature(feature: FeatureStatus, local: LocalModels | undefined, providers: AiProviders) {
  const t = messages().aiModels;
  const follows = feature.via === "default" || (feature.mode === "default" && feature.via !== "none");
  const prefix = follows ? t.followsDefault : "";
  if (feature.effective === "managed" && feature.service)
    return `${prefix}API · ${providers.service?.name ?? feature.service.name} · ${feature.service.model}`;
  if (feature.effective === "remote" && feature.effectiveHost)
    return `${prefix}API · ${providerName(feature.baseUrl && feature.via === "capability" ? feature.baseUrl : (providers.default.baseUrl ?? ""))} · ${feature.effectiveModel}`;
  if (apiIncomplete(feature, providers)) {
    if (feature.mode === "default" && providers.default.effective === "remote")
      return `${prefix}${t.apiChooseModel(providerName(providers.default.baseUrl))}`;
    if (!feature.local.available) return t.noLocalModel;
    return t.apiIncomplete;
  }
  if (!feature.local.available) return t.noLocalModel;
  const chosen = chosenLocal(local);
  const name = chosen ? ` · ${chosen.label}` : "";
  const state = progress(local) ?? (local?.error ? t.downloadFailed(local.error.message) : "");
  return `${prefix}${t.local}${name}${state ? ` · ${state}` : ""}`;
}

/** L’état d’une fonctionnalité, en une étiquette. */
function featureTag(feature: FeatureStatus, local: LocalModels | undefined, providers: AiProviders | undefined): Tag {
  const t = messages().aiModels.tags;
  if (local?.downloading && feature.effective === "local") return { label: t.downloading, tone: "info" };
  if (feature.effective !== "local") return { label: t.ready, tone: "success" };
  if (!feature.local.available || apiIncomplete(feature, providers)) return { label: t.toConfigure, tone: "warning" };
  const chosen = chosenLocal(local);
  if (chosen && !chosen.installed) return { label: t.toDownload, tone: "warning" };
  return feature.local.ready || chosen?.installed
    ? { label: t.ready, tone: "success" }
    : { label: t.toDownload, tone: "warning" };
}

/**
 * Ligne « Décisions apprises · Laya 0.5 », sous « Décisions » : le modèle de l’aiguilleur de la pastille (AP-91). Il se
 * télécharge seul en arrière-plan (`learned/model.rs`) ; « Télécharger » le lance tout de suite, ou le reprend.
 */
function learnedRow(
  learned: LearnedModel | undefined,
  error: string | undefined,
  download: () => void,
): Setting | null {
  const t = messages().aiModels;
  if (!learned) {
    if (!error) return null;
    return {
      id: "feature-learned",
      type: "item",
      label: t.learned.label,
      ...featureTile("decisions"),
      description: t.learned.readFailed(error),
    };
  }
  const size = learned.sizeMb * 1024 * 1024;
  const progress =
    learned.status === "downloading"
      ? learned.total
        ? t.progress(formatSize(learned.received ?? 0), formatSize(learned.total))
        : t.downloadingNow
      : learned.error
        ? t.downloadFailed(learned.error)
        : (learned.damaged ?? "");
  const tag: Tag =
    learned.status === "downloading"
      ? { label: t.tags.downloading, tone: "info" }
      : learned.status === "ready"
        ? { label: t.tags.ready, tone: "success" }
        : { label: t.tags.toDownload, tone: "warning" };
  return {
    id: "feature-learned",
    type: "item",
    label: t.learned.label,
    ...featureTile("decisions"),
    description: `${t.learned.description(formatSize(size))}${progress ? ` · ${progress}` : ""}`,
    tags: [tag],
    actions:
      learned.status === "missing" || learned.status === "damaged"
        ? [
            {
              id: "download",
              label: t.download(Boolean(learned.error || learned.damaged), formatSize(size)),
              onPress: download,
            },
          ]
        : [],
  };
}

/** La ligne du modèle de l’aiguilleur, juste sous « Décisions » : une seconde option de cette fonctionnalité. */
function withLearned(rows: Setting[], learned: Setting | null): Setting[] {
  const at = rows.findIndex((row) => row.id === "feature-decisions");
  if (!learned || at < 0) return rows;
  return [...rows.slice(0, at + 1), learned, ...rows.slice(at + 1)];
}

/** Pourquoi un module utilise ce qu’il utilise. */
function describeStep(step: AiSetupStep): string {
  const t = messages().aiModels.step;
  const what =
    step.provider === "local"
      ? step.model
        ? t.localModel(step.model)
        : t.local
      : step.provider
        ? t.modelAt(String(step.model), String(step.host))
        : step.via === "secret"
          ? t.secretNone
          : t.nothing;
  const why: Record<AiSetupStep["via"], string> = t.why;
  const reason = why[step.via] ? ` · ${why[step.via]}` : "";
  const proposed = describeRecommended(step);
  const note = proposed && step.via !== "recommended" ? t.proposes(proposed) : "";
  const secret = step.secret && step.provider ? t.secretOnly : "";
  return `${what}${reason}.${note}${secret}`;
}

/**
 * Rubrique « Modèles d’IA » : tous les modèles d’Alfred au même endroit, en quatre sections. « Par défaut » : cet
 * ordinateur ou une API (fournisseur, clé), pour toutes les fonctionnalités. « Par fonctionnalité » : une ligne
 * chacune, « Configurer… » ouvre la modale. « Par module » : ce que chaque module utilise, et pourquoi. Puis la
 * source des téléchargements et l’espace pris par les modèles locaux.
 *
 * Chargement : les dernières valeurs connues s’affichent tout de suite ; `ai.providers`, `ai.localModels` et
 * `ai.moduleProviders` se lisent en parallèle, chacun en un appel ; une section attend la sienne, les autres
 * s’affichent. Une lecture en échec le dit dans sa section ; l’avancement d’un téléchargement vient du cœur (`ai:local`).
 */
export function useAiModelsSections(only?: string): SettingsSection[] {
  return useAiModels(only).sections;
}

/** Rubrique « Modèles d’IA » des Réglages, avec son état : combien de fonctionnalités sont prêtes. */
export function useAiModelsRubric(): RubricView {
  return useAiModels();
}

function useAiModels(only?: string): RubricView {
  const [providers, setProviders] = useLastKnown<AiProviders | undefined>("ia/fournisseurs", undefined);
  const [locals, setLocals] = useLastKnown<LocalModels[] | undefined>("ia/modeles-locaux", undefined);
  const [modules, setModules] = useLastKnown<ModuleProviders["modules"] | undefined>("ia/modules", undefined);
  const [learned, setLearned] = useLastKnown<LearnedModel | undefined>("ia/decisions-apprises", undefined);
  const [errors, setErrors] = useState<{ providers?: string; locals?: string; modules?: string; learned?: string }>({});
  const openForm = useOpenForm();
  const t = useT();
  const m = t.aiModels;

  const loadProviders = useCallback(async () => {
    try {
      setProviders(await readProviders());
      setErrors((current) => ({ ...current, providers: undefined }));
    } catch (failure) {
      const message = errorMessage(failure);
      setErrors((current) => ({ ...current, providers: message }));
    }
  }, [setProviders]);
  const loadLocals = useCallback(async () => {
    try {
      setLocals(await readLocalModels());
      setErrors((current) => ({ ...current, locals: undefined }));
    } catch (failure) {
      const message = errorMessage(failure);
      setErrors((current) => ({ ...current, locals: message }));
    }
  }, [setLocals]);
  const loadModules = useCallback(async () => {
    try {
      setModules(await readModuleProviders());
      setErrors((current) => ({ ...current, modules: undefined }));
    } catch (failure) {
      const message = errorMessage(failure);
      setErrors((current) => ({ ...current, modules: message }));
    }
  }, [setModules]);
  const loadLearned = useCallback(async () => {
    try {
      setLearned(await readLearnedModel());
      setErrors((current) => ({ ...current, learned: undefined }));
    } catch (failure) {
      const message = errorMessage(failure);
      setErrors((current) => ({ ...current, learned: message }));
    }
  }, [setLearned]);
  const loadAll = useCallback(() => {
    void loadProviders();
    void loadLocals();
    void loadModules();
    void loadLearned();
  }, [loadProviders, loadLocals, loadModules, loadLearned]);

  useEffect(() => {
    loadAll();
    const stops = [
      ...EVENTS.filter((event) => event !== "ai:local").map((event) => onNativeEvent(event, loadAll)),
      // Pendant un téléchargement, le cœur annonce l’avancement chaque seconde : seule la ligne change, sans relecture.
      onNativeEvent("ai:local", (payload) => {
        const { capability, downloading } = (payload ?? {}) as {
          capability?: string;
          downloading?: LocalModels["downloading"];
        };
        if (capability && downloading) {
          setLocals((current) =>
            current?.map((local) => (local.capability === capability ? { ...local, downloading } : local)),
          );
          return;
        }
        loadAll();
      }),
      // Le modèle de l’aiguilleur : son état seul, relu à chaque annonce (avancement compris).
      onNativeEvent("learned:changed", () => void loadLearned()),
      onCoreCatchUp(loadAll),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [loadAll, loadLearned, setLocals]);

  /** Une action des modales : l’échec se dit en message, puis tout se relit. */
  const run = (work: () => Promise<unknown>, failure: string) => {
    void work()
      .catch((error) => notify({ title: failure, description: errorMessage(error), tone: "error" }))
      .finally(loadAll);
  };

  const test = (args: Record<string, unknown>) =>
    run(async () => {
      const result = await testProvider(args);
      notify({
        title: result.ok ? m.testOk : m.testUnexpected,
        description: result.message,
        tone: result.ok ? "success" : "error",
      });
    }, m.testFailed);

  const localOf = (capability: string) => locals?.find((local) => local.capability === capability);

  // Par défaut.
  const fallback = providers?.default;
  const defaultSection: SettingsSection = {
    id: "default",
    title: m.defaultTitle,
    hint: m.defaultDescription,
    isLoading: !providers && !errors.providers,
    settings: providers
      ? [
          {
            id: "default-mode",
            type: "item",
            label: m.defaultSetting,
            description:
              fallback?.effective === "remote"
                ? `${describeDefault(providers)} · ${fallback.host}${fallback.hasKey ? m.keySaved : ""}`
                : fallback?.effective === "managed"
                  ? `${describeDefault(providers)} · ${providers.service?.host}${m.noKeyNeeded}`
                  : m.localDescription,
            actions: [
              {
                id: "configure",
                label: m.configureAction,
                onPress: () => run(() => configureDefault(openForm, providers), m.notSaved),
              },
              ...(fallback?.effective === "remote"
                ? [{ id: "test", label: m.test, onPress: () => test({ capability: "default", mode: "remote" }) }]
                : []),
            ],
          },
        ]
      : [],
    content: errors.providers ? (
      <Alert announce tone="danger" title={m.readFailed}>
        {errors.providers}
      </Alert>
    ) : undefined,
  };

  // Par fonctionnalité.
  const featureRows: Setting[] = providers
    ? features(t).flatMap(({ capability, label }) => {
        const feature = providers.providers.find((item) => item.capability === capability);
        if (!feature) return [];
        const local = localOf(capability);
        const chosen = chosenLocal(local);
        const missing = feature.effective === "local" && chosen && !chosen.installed && chosen.id !== "kokoro";
        const named = { ...feature, label };
        return [
          {
            id: `feature-${capability}`,
            type: "item",
            label,
            ...featureTile(capability),
            description: describeFeature(feature, local, providers),
            tags: [featureTag(feature, local, providers)],
            actions: [
              {
                id: "configure",
                label: m.configureAction,
                onPress: () => run(() => configureFeature(openForm, named, local, providers), m.notSaved),
              },
              ...(missing && !local?.downloading
                ? [
                    {
                      id: "download",
                      label: m.download(Boolean(local?.error), formatSize(chosen.bytes)),
                      onPress: () => run(() => downloadLocalModel(capability, chosen.id), m.downloadNotStarted),
                    },
                  ]
                : []),
              ...(feature.effective !== "local"
                ? [{ id: "test", label: m.test, onPress: () => test({ capability }) }]
                : []),
            ],
          } satisfies Setting,
        ];
      })
    : [];
  const featureSection: SettingsSection = {
    id: "features",
    title: m.featuresTitle,
    hint: m.featuresDescription,
    statusColumn: true,
    isLoading: !providers && !errors.providers,
    settings: withLearned(
      featureRows,
      learnedRow(learned, errors.learned, () => run(downloadLearnedModel, m.downloadNotStarted)),
    ),
    content: errors.locals ? (
      <Alert tone="warning" title={m.localStateFailed}>
        {errors.locals}
      </Alert>
    ) : undefined,
  };

  // Par module.
  const moduleRows: Setting[] = (modules ?? [])
    .filter((module) => only === undefined || module.module === only)
    .flatMap((module) =>
      module.steps.map(
        (step): Setting => ({
          id: `module-${module.module}-${step.capability}`,
          type: "item",
          label: only ? step.label : `${module.name}${step.secret ? m.secretSuffix : ""} · ${step.label}`,
          description: describeStep(step),
          tags: [
            step.state === "ready"
              ? { label: m.tags.ready, tone: "success" }
              : { label: step.optional ? m.tags.optional : m.tags.toConfigure, tone: "warning" },
          ],
          actions: [
            {
              id: "configure",
              label: m.configureAction,
              onPress: () =>
                run(() => configureModule(openForm, step, module.name, localOf(step.capability)), m.moduleNotSaved),
            },
            ...(step.provider && step.provider !== "local"
              ? [
                  {
                    id: "test",
                    label: m.test,
                    onPress: () => test({ capability: step.capability, module: step.module }),
                  },
                ]
              : []),
            // Depuis la vue d’ensemble : tous les réglages du module, sur sa page.
            ...(only
              ? []
              : [{ id: "module", label: m.moduleSettings, onPress: () => openModuleSettings(module.module) }]),
          ],
        }),
      ),
    );
  const moduleSection: SettingsSection = {
    id: "modules",
    title: only ? m.moduleFeaturesTitle : m.modulesTitle,
    hint: only ? undefined : m.modulesDescription,
    statusColumn: true,
    isLoading: !modules && !errors.modules,
    settings: moduleRows,
    emptyMessage: only ? m.moduleFeaturesEmpty : m.modulesEmpty,
    content: errors.modules ? (
      <Alert tone="danger" title={m.modulesReadFailed}>
        {errors.modules}
      </Alert>
    ) : undefined,
  };

  // Téléchargement des modèles locaux : la source, et la place prise.
  const removable = (locals ?? []).flatMap((local) =>
    [
      ...(local.removable ? local.options.filter((option) => option.installed && option.id !== local.current) : []),
      ...(local.former ?? []),
    ]
      .filter((option) => option.bytes > 0)
      .map((option) => ({ capability: local.capability, option })),
  );
  const used = (locals ?? [])
    .flatMap((local) => [...local.options, ...(local.former ?? [])])
    .filter((option) => option.installed)
    .reduce((total, option) => total + option.bytes, 0);
  const free = async () => {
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
            description: features(t).find((feature) => feature.capability === capability)?.label,
          })),
        },
      ],
      onSubmit: async (entered) => {
        for (const value of entered.models as string[]) {
          const [capability, ...rest] = value.split("/");
          await removeLocalModel(capability, rest.join("/"));
        }
      },
    });
    if (values) notify({ title: m.free.done, tone: "success" });
  };
  const placeSection: SettingsSection = {
    id: "downloads",
    title: t.rubrics.ai.place,
    hint: m.downloads.description,
    settings: [
      {
        id: "space",
        type: "item",
        label: m.downloads.space,
        description: locals ? m.downloads.used(formatSize(used), removable.length) : "…",
        actions: removable.length
          ? [{ id: "free", label: m.downloads.free, onPress: () => run(free, m.downloads.notRemoved) }]
          : [],
      },
    ],
  };

  if (only !== undefined) return { sections: [moduleSection] };
  // L’essentiel reste visible : où tourne l’IA, ce qu’elle fait, la place prise. Le détail par module est replié sous
  // « Avancé » ; les modèles secrets sont dans « Accès et confidentialité », la source dans « Source des modèles ».
  const ready = featureRows.filter((row) => row.type === "item" && row.tags?.[0]?.tone === "success").length;
  return {
    sections: [defaultSection, featureSection, placeSection, { ...moduleSection, advanced: true }],
    status: providers
      ? { label: t.rubrics.status.aiReady(ready, featureRows.length), tone: ready > 0 ? "success" : "warning" }
      : undefined,
  };
}

/**
 * Les fonctionnalités d’IA d’un module (transcription, recherche par le sens…), pour sa page de Réglages : les mêmes
 * lignes que « Par module » de Réglages → Modèles d’IA, sans le nom du module.
 */
export function useModuleFeaturesSection(module: string): SettingsSection {
  return useAiModelsSections(module)[0] as SettingsSection;
}
