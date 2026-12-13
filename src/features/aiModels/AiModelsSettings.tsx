import { useCallback, useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { AiSetupStep } from "../setup/api";
import { formatSize } from "../space/BackupsSection";
import { describeSource, useModelSource } from "../space/ModelSourceSection";
import {
  type AiProviders,
  downloadLocalModel,
  errorMessage,
  type FeatureStatus,
  type LocalModels,
  type ModuleProviders,
  providerName,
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
import { useSecretModelsSection } from "./secretSettings";

/** Les fonctionnalités, dans l’ordre de la page, avec leur nom simple. */
const FEATURES: { capability: string; label: string }[] = [
  { capability: "embeddings", label: "Recherche par le sens" },
  { capability: "ocr", label: "Lecture du texte des images" },
  { capability: "vision", label: "Compréhension des images" },
  { capability: "decisions", label: "Décisions" },
  { capability: "transcription", label: "Transcription de la parole" },
  { capability: "diarization", label: "Reconnaissance des locuteurs" },
  { capability: "speech", label: "Voix d’Alfred" },
  { capability: "llm", label: "Modèle de langage" },
];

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
  return download.total
    ? `Téléchargement : ${formatSize(download.received)} sur ${formatSize(download.total)}.`
    : "Téléchargement en cours…";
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
export function describeFeature(feature: FeatureStatus, local: LocalModels | undefined, providers: AiProviders) {
  const follows = feature.via === "default" || (feature.mode === "default" && feature.via !== "none");
  const prefix = follows ? "Suit le réglage par défaut · " : "";
  if (feature.effective === "managed" && feature.service)
    return `${prefix}API · ${providers.service?.name ?? feature.service.name} · ${feature.service.model}`;
  if (feature.effective === "remote" && feature.effectiveHost)
    return `${prefix}API · ${providerName(feature.baseUrl && feature.via === "capability" ? feature.baseUrl : (providers.default.baseUrl ?? ""))} · ${feature.effectiveModel}`;
  if (apiIncomplete(feature, providers)) {
    if (feature.mode === "default" && providers.default.effective === "remote")
      return `${prefix}API · ${providerName(providers.default.baseUrl)} : choisissez son modèle.`;
    if (!feature.local.available) return "Aucun modèle sur cet ordinateur : choisissez une API.";
    return "L’API n’est pas complète : cet ordinateur sert en attendant.";
  }
  if (!feature.local.available) return "Aucun modèle sur cet ordinateur : choisissez une API.";
  const chosen = chosenLocal(local);
  const name = chosen ? ` · ${chosen.label}` : "";
  const state = progress(local) ?? (local?.error ? `Le téléchargement a échoué : ${local.error.message}` : "");
  return `${prefix}Local${name}${state ? ` · ${state}` : ""}`;
}

/** L’état d’une fonctionnalité, en une étiquette. */
function featureTag(feature: FeatureStatus, local: LocalModels | undefined, providers: AiProviders | undefined): Tag {
  if (local?.downloading && feature.effective === "local") return { label: "Téléchargement", tone: "info" };
  if (feature.effective !== "local") return { label: "Prêt", tone: "success" };
  if (!feature.local.available || apiIncomplete(feature, providers)) return { label: "À configurer", tone: "warning" };
  const chosen = chosenLocal(local);
  if (chosen && !chosen.installed) return { label: "À télécharger", tone: "warning" };
  return feature.local.ready || chosen?.installed
    ? { label: "Prêt", tone: "success" }
    : { label: "À télécharger", tone: "warning" };
}

/** Pourquoi un module utilise ce qu’il utilise. */
function describeStep(step: AiSetupStep): string {
  const what =
    step.provider === "local"
      ? step.model
        ? `${step.model}, sur cet ordinateur`
        : "Sur cet ordinateur"
      : step.provider
        ? `${step.model} chez ${step.host}`
        : step.via === "secret"
          ? "Module secret : aucun modèle secret pour cette fonctionnalité"
          : "Rien d’utilisable : à configurer";
  const why: Record<AiSetupStep["via"], string> = {
    module: "votre choix pour ce module",
    recommended: "recommandé par le module",
    capability: "réglage général",
    default: "réglage par défaut",
    service: "réglage par défaut",
    local: "modèle installé",
    publisher: "service par défaut du module",
    secret: "local, ou API estampillée secrète",
    none: "",
  };
  const reason = why[step.via] ? ` · ${why[step.via]}` : "";
  const proposed = describeRecommended(step);
  const note = proposed && step.via !== "recommended" ? ` Le module propose ${proposed}.` : "";
  const secret = step.secret && step.provider ? " Module secret : seuls les modèles secrets servent." : "";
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
export function useAiModelsSections(): SettingsSection[] {
  const [providers, setProviders] = useLastKnown<AiProviders | undefined>("ia/fournisseurs", undefined);
  const [locals, setLocals] = useLastKnown<LocalModels[] | undefined>("ia/modeles-locaux", undefined);
  const [modules, setModules] = useLastKnown<ModuleProviders["modules"] | undefined>("ia/modules", undefined);
  const [errors, setErrors] = useState<{ providers?: string; locals?: string; modules?: string }>({});
  const source = useModelSource();
  const openForm = useOpenForm();
  const secretSection = useSecretModelsSection();

  const loadProviders = useCallback(async () => {
    try {
      setProviders(await readProviders());
      setErrors((current) => ({ ...current, providers: undefined }));
    } catch (failure) {
      setErrors((current) => ({ ...current, providers: errorMessage(failure) }));
    }
  }, [setProviders]);
  const loadLocals = useCallback(async () => {
    try {
      setLocals(await readLocalModels());
      setErrors((current) => ({ ...current, locals: undefined }));
    } catch (failure) {
      setErrors((current) => ({ ...current, locals: errorMessage(failure) }));
    }
  }, [setLocals]);
  const loadModules = useCallback(async () => {
    try {
      setModules(await readModuleProviders());
      setErrors((current) => ({ ...current, modules: undefined }));
    } catch (failure) {
      setErrors((current) => ({ ...current, modules: errorMessage(failure) }));
    }
  }, [setModules]);
  const loadAll = useCallback(() => {
    void loadProviders();
    void loadLocals();
    void loadModules();
  }, [loadProviders, loadLocals, loadModules]);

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
      onCoreCatchUp(loadAll),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [loadAll, setLocals]);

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
        title: result.ok ? "API jointe" : "L’API ne répond pas comme attendu",
        description: result.message,
        tone: result.ok ? "success" : "error",
      });
    }, "Essai impossible");

  const localOf = (capability: string) => locals?.find((local) => local.capability === capability);

  // Par défaut.
  const fallback = providers?.default;
  const defaultSection: SettingsSection = {
    id: "default",
    title: "Par défaut",
    description: "Pour toutes les fonctionnalités : sur cet ordinateur, ou par une API dont la clé se saisit une fois.",
    isLoading: !providers && !errors.providers,
    settings: providers
      ? [
          {
            id: "default-mode",
            type: "item",
            label: "Réglage par défaut",
            description:
              fallback?.effective === "remote"
                ? `${describeDefault(providers)} · ${fallback.host}${fallback.hasKey ? " · clé enregistrée" : ""}`
                : fallback?.effective === "managed"
                  ? `${describeDefault(providers)} · ${providers.service?.host}, sans clé à saisir`
                  : "Sur cet ordinateur : les modèles se téléchargent une fois, rien ne quitte l’ordinateur.",
            actions: [
              {
                id: "configure",
                label: "Configurer…",
                onPress: () => run(() => configureDefault(openForm, providers), "Le réglage n’a pas été enregistré"),
              },
              ...(fallback?.effective === "remote"
                ? [{ id: "test", label: "Tester", onPress: () => test({ capability: "default", mode: "remote" }) }]
                : []),
            ],
          },
        ]
      : [],
    content: errors.providers ? (
      <Alert announce tone="danger" title="Les modèles d’IA n’ont pas pu être lus">
        {errors.providers}
      </Alert>
    ) : undefined,
  };

  // Par fonctionnalité.
  const featureRows: Setting[] = providers
    ? FEATURES.flatMap(({ capability, label }) => {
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
            description: describeFeature(feature, local, providers),
            tags: [featureTag(feature, local, providers)],
            actions: [
              {
                id: "configure",
                label: "Configurer…",
                onPress: () =>
                  run(() => configureFeature(openForm, named, local, providers), "Le réglage n’a pas été enregistré"),
              },
              ...(missing && !local?.downloading
                ? [
                    {
                      id: "download",
                      label: `${local?.error ? "Réessayer" : "Télécharger"} (${formatSize(chosen.bytes)})`,
                      onPress: () =>
                        run(
                          () => downloadLocalModel(capability, chosen.id),
                          "Le téléchargement du modèle n’a pas commencé",
                        ),
                    },
                  ]
                : []),
              ...(feature.effective !== "local"
                ? [{ id: "test", label: "Tester", onPress: () => test({ capability }) }]
                : []),
            ],
          } satisfies Setting,
        ];
      })
    : [];
  const featureSection: SettingsSection = {
    id: "features",
    title: "Par fonctionnalité",
    description: "Chacune suit le réglage par défaut, ou a le sien : un seul modèle, téléchargé s’il manque.",
    statusColumn: true,
    isLoading: !providers && !errors.providers,
    settings: featureRows,
    content: errors.locals ? (
      <Alert tone="warning" title="L’état des modèles locaux n’a pas pu être lu">
        {errors.locals}
      </Alert>
    ) : undefined,
  };

  // Par module.
  const moduleRows: Setting[] = (modules ?? []).flatMap((module) =>
    module.steps.map(
      (step): Setting => ({
        id: `module-${module.module}-${step.capability}`,
        type: "item",
        label: `${module.name}${step.secret ? " (secret)" : ""} · ${step.label}`,
        description: describeStep(step),
        tags: [
          step.state === "ready"
            ? { label: "Prêt", tone: "success" }
            : { label: step.optional ? "Facultatif" : "À configurer", tone: "warning" },
        ],
        actions: [
          {
            id: "configure",
            label: "Configurer…",
            onPress: () =>
              run(
                () => configureModule(openForm, step, module.name, localOf(step.capability)),
                "Le choix du module n’a pas été enregistré",
              ),
          },
          ...(step.provider && step.provider !== "local"
            ? [
                {
                  id: "test",
                  label: "Tester",
                  onPress: () => test({ capability: step.capability, module: step.module }),
                },
              ]
            : []),
        ],
      }),
    ),
  );
  const moduleSection: SettingsSection = {
    id: "modules",
    title: "Par module",
    description:
      "Un module peut recommander un modèle : il passe devant le réglage de la fonctionnalité. Vous pouvez le remplacer.",
    statusColumn: true,
    isLoading: !modules && !errors.modules,
    settings: moduleRows,
    emptyMessage: "Aucun module installé n’utilise de modèle d’IA.",
    content: errors.modules ? (
      <Alert tone="danger" title="Les modèles des modules n’ont pas pu être lus">
        {errors.modules}
      </Alert>
    ) : undefined,
  };

  // Téléchargement des modèles locaux : la source, et la place prise.
  const removable = (locals ?? []).flatMap((local) =>
    local.removable
      ? local.options
          .filter((option) => option.installed && option.id !== local.current && option.bytes > 0)
          .map((option) => ({ capability: local.capability, option }))
      : [],
  );
  const used = (locals ?? [])
    .flatMap((local) => local.options)
    .filter((option) => option.installed)
    .reduce((total, option) => total + option.bytes, 0);
  const free = async () => {
    const values = await openForm({
      title: "Libérer de la place",
      description: "Les modèles téléchargés qui ne servent pas. Ils pourront être téléchargés à nouveau.",
      submitLabel: "Supprimer",
      fields: [
        {
          name: "models",
          type: "checkboxGroup",
          label: "Modèles à supprimer",
          isRequired: true,
          options: removable.map(({ capability, option }) => ({
            value: `${capability}/${option.id}`,
            label: `${option.label} · ${formatSize(option.bytes)}`,
            description: FEATURES.find((feature) => feature.capability === capability)?.label,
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
    if (values) notify({ title: "Place libérée", tone: "success" });
  };
  const downloadSection: SettingsSection = {
    id: "downloads",
    title: "Téléchargement des modèles locaux",
    description: "D’où viennent les modèles de cet ordinateur. Cela ne règle pas les API.",
    settings: [
      {
        id: "source",
        type: "item",
        label: "Source des téléchargements",
        description: source.source ? describeSource(source.source) : "…",
        actions: [
          {
            id: "edit",
            label: "Changer la source des modèles…",
            isDisabled: !source.source,
            onPress: () => void source.edit(),
          },
        ],
      },
      {
        id: "space",
        type: "item",
        label: "Espace utilisé",
        description: locals
          ? `${formatSize(used)} de modèles sur cet ordinateur${removable.length ? `, dont ${removable.length} ${removable.length > 1 ? "qui ne servent pas" : "qui ne sert pas"}` : ""}.`
          : "…",
        actions: removable.length
          ? [{ id: "free", label: "Libérer…", onPress: () => run(free, "Les modèles n’ont pas été supprimés") }]
          : [],
      },
    ],
    content: source.error ? (
      <Alert tone="danger" title="La source des modèles n’a pas pu être lue">
        {source.error}
      </Alert>
    ) : undefined,
  };

  return [defaultSection, featureSection, secretSection, moduleSection, downloadSection];
}
