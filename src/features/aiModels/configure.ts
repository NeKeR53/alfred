/**
 * La configuration d’une fonctionnalité d’IA, en courtes modales de socle-ui qui s’enchaînent ; chacune ne montre que
 * ses champs (le formulaire en modale ne cache pas un champ selon un autre) :
 *
 * 1. « Où ça tourne » : comme le réglage par défaut (ou comme proposé par le module), sur cet ordinateur, ou par une
 *    API ;
 * 2. sur cet ordinateur : un seul choix de modèle, avec sa taille et s’il est téléchargé ; un modèle absent se
 *    télécharge à l’enregistrement ;
 * 3. par une API : le fournisseur, l’adresse et la clé ; « Continuer » demande la liste de ses modèles ;
 * 4. le modèle, dans cette liste (ou saisi, si le service n’en donne pas) ; l’enregistrement l’essaie d’abord, et la
 *    modale reste ouverte avec le message s’il échoue.
 *
 * Rien n’est rangé avant la dernière étape : fermer une modale annule tout.
 */
import type { FormField, OpenFormFunction } from "socle-ui";
import { notify } from "../../shell/notifications";
import type { AiSetupStep } from "../setup/api";
import { formatSize } from "../space/BackupsSection";
import { getVoiceSettings, saveVoiceSettings } from "../voice/api";
import {
  type AiProviders,
  chooseLocalModel,
  downloadLocalModel,
  type FeatureStatus,
  hostOf,
  type LocalModels,
  type LocalOption,
  listModels,
  type ModelList,
  PROVIDERS,
  providerName,
  providerOf,
  setDefaultProvider,
  setModuleProvider,
  setProvider,
  testProvider,
} from "./api";

/** Valeur du fournisseur « Service IA d’Alfred » dans la liste. */
const ALFRED = "alfred";
/** Option « un fichier de cet ordinateur » du modèle de dictée. */
const FILE = "file";
/** Kokoro, une voix dont les fichiers s’indiquent à la main. */
const KOKORO = "kokoro";

/** Où une configuration est rangée : le réglage d’une fonctionnalité, ou celui d’un module. */
export interface Target {
  capability: string;
  label: string;
  module?: string;
}

/** Une option de modèle local, en une ligne : nom, taille, téléchargé ou non. */
export function localOptionLabel(option: LocalOption): string {
  const size = option.bytes ? ` · ${formatSize(option.bytes)}` : "";
  const state = option.installed ? "téléchargé" : "à télécharger";
  return `${option.label}${size} · ${state}${option.recommended ? " · conseillé" : ""}`;
}

/** Le modèle local retenu (choisi s’il manque, sinon celui qui sert). */
export function chosenLocal(local: LocalModels | undefined): LocalOption | undefined {
  const id = local?.wanted ?? local?.current;
  return local?.options.find((option) => option.id === id);
}

/** Le réglage par défaut en une phrase courte. */
export function describeDefault(providers: AiProviders | undefined): string {
  const fallback = providers?.default;
  if (!fallback) return "…";
  if (fallback.effective === "managed" && providers?.service) return `API · ${providers.service.name}`;
  if (fallback.effective === "remote")
    return `API · ${providerName(fallback.baseUrl)}${fallback.hasKey ? "" : " · sans clé"}`;
  return "Sur cet ordinateur";
}

/** Étape « Où ça tourne ». */
async function askMode(
  openForm: OpenFormFunction,
  title: string,
  description: string,
  options: { value: string; label: string; description?: string }[],
  current: string,
): Promise<string | null> {
  const values = await openForm({
    title,
    description,
    submitLabel: "Continuer",
    initialValues: { mode: options.some((option) => option.value === current) ? current : options[0]?.value },
    fields: [{ name: "mode", type: "radio", label: "Où ça tourne", isRequired: true, options }],
  });
  return values ? String(values.mode) : null;
}

/** Étape « Modèle sur cet ordinateur » : un seul choix ; un modèle absent se télécharge à l’enregistrement. */
async function askLocalModel(
  openForm: OpenFormFunction,
  target: Target,
  local: LocalModels,
  save: () => Promise<void>,
): Promise<boolean> {
  const options = local.options.map((option) => ({ id: option.id, label: localOptionLabel(option) }));
  if (target.capability === "transcription" && !options.some((option) => option.id === FILE))
    options.push({ id: FILE, label: "Un fichier de cet ordinateur…" });
  const current = chosenLocal(local)?.id ?? local.options.find((option) => option.recommended)?.id ?? null;
  const values = await openForm({
    title: `${target.label} : modèle sur cet ordinateur`,
    description: target.module
      ? "Le modèle local est le même pour tout Alfred. Un modèle absent se télécharge à l’enregistrement, en arrière-plan."
      : "Un modèle absent se télécharge à l’enregistrement, en arrière-plan ; il sert dès qu’il est là.",
    submitLabel: "Enregistrer",
    initialValues: { model: current },
    fields: [{ name: "model", type: "select", label: "Modèle", isRequired: true, options }],
    onSubmit: async (values) => {
      const model = String(values.model);
      if (model === FILE) return;
      await save();
      const option = local.options.find((item) => item.id === model);
      await chooseLocalModel(target.capability, model);
      if (model === KOKORO) return;
      if (option && !option.installed) {
        await downloadLocalModel(target.capability, model);
        notify({
          title: `${option.label} : téléchargement lancé`,
          description: `${formatSize(option.bytes)}, en arrière-plan. La ligne suit l’avancement.`,
          tone: "info",
        });
      } else {
        notify({ title: `${target.label} : ${option?.label ?? model}`, tone: "success" });
      }
    },
  });
  if (!values) return false;
  if (values.model === KOKORO) return configureKokoro(openForm, local);
  if (values.model === FILE) {
    const file = await openForm({
      title: "Modèle de dictée : un fichier",
      description: "Un modèle GGUF, ou ggml de Whisper, déjà sur cet ordinateur.",
      submitLabel: "Enregistrer",
      fields: [
        {
          name: "path",
          label: "Chemin du fichier",
          isRequired: true,
          placeholder: "~/models/ggml-large-v3-turbo.bin",
          autoComplete: "off",
        },
      ],
      onSubmit: async (entered) => {
        await save();
        await chooseLocalModel(target.capability, FILE, String(entered.path));
        notify({ title: "Modèle de dictée enregistré", tone: "success" });
      },
    });
    return Boolean(file);
  }
  return true;
}

/** Kokoro : ses fichiers, indiqués à la main (rien à télécharger par Alfred). */
async function configureKokoro(openForm: OpenFormFunction, local: LocalModels): Promise<boolean> {
  const paths = local.kokoro;
  const values = await openForm({
    title: "Voix d’Alfred : Kokoro",
    description: "kokoro-onnx, installé à part : ses fichiers sur cet ordinateur.",
    submitLabel: "Enregistrer",
    initialValues: { python: paths?.python ?? "", model: paths?.model ?? "", voices: paths?.voices ?? "" },
    fields: [
      {
        name: "python",
        label: "Python de Kokoro",
        isRequired: true,
        autoComplete: "off",
        description: "L’interpréteur où kokoro-onnx est installé.",
      },
      {
        name: "model",
        label: "Modèle Kokoro",
        isRequired: true,
        autoComplete: "off",
        description: "Fichier kokoro-v1.0.onnx.",
      },
      {
        name: "voices",
        label: "Voix Kokoro",
        isRequired: true,
        autoComplete: "off",
        description: "Fichier voices-v1.0.bin.",
      },
    ],
    onSubmit: async (entered) => {
      const config = await getVoiceSettings();
      await saveVoiceSettings({
        ...config,
        ttsBackend: "kokoro",
        kokoroPython: String(entered.python),
        kokoroModel: String(entered.model),
        kokoroVoices: String(entered.voices),
      });
      notify({ title: "Voix d’Alfred : Kokoro", tone: "success" });
    },
  });
  return Boolean(values);
}

/** Ce qu’il faut pour appeler une API. */
interface Api {
  baseUrl: string;
  key: string;
}

/**
 * Étape « API » : le fournisseur (avec le service IA d’Alfred, s’il existe), l’adresse et la clé. Rend l’API et la
 * liste de ses modèles, `"alfred"` pour le service d’Alfred, ou `null` si la modale est fermée. Un refus de la clé,
 * une adresse injoignable : la modale reste ouverte avec le message.
 */
async function askApi(
  openForm: OpenFormFunction,
  title: string,
  saved: { baseUrl: string; hasKey: boolean },
  alfred: string | null,
  list: (api: Api) => Promise<ModelList>,
): Promise<{ api: Api; models: ModelList } | typeof ALFRED | null> {
  let result: { api: Api; models: ModelList } | undefined;
  const providers = [
    ...(alfred ? [{ id: ALFRED, label: alfred }] : []),
    ...PROVIDERS.map((provider) => ({ id: provider.id, label: provider.label })),
    { id: "other", label: "Autre service compatible OpenAI" },
  ];
  const presets = PROVIDERS.map((provider) => `${provider.label} : ${hostOf(provider.baseUrl)}`).join(", ");
  const values = await openForm({
    title,
    description: "Une API compatible OpenAI. Après « Continuer », Alfred lit la liste de ses modèles.",
    submitLabel: "Continuer",
    initialValues: {
      provider: saved.baseUrl ? providerOf(saved.baseUrl) : alfred ? ALFRED : "openai",
      baseUrl: saved.baseUrl && providerOf(saved.baseUrl) === "other" ? saved.baseUrl : "",
      key: "",
    },
    fields: [
      { name: "provider", type: "select", label: "Fournisseur", isRequired: true, options: providers },
      {
        name: "baseUrl",
        type: "url",
        label: "Adresse",
        placeholder: "https://api.example.com/v1",
        autoComplete: "off",
        description: `Vide : celle du fournisseur (${presets}). À remplir pour « Autre » ou un proxy.`,
        validate: (value, values) => {
          const text = String(value ?? "").trim();
          if (values.provider === "other" && !text) return "Saisissez l’adresse de l’API, par exemple https://…/v1.";
          return text && !/^https?:\/\/\S+$/i.test(text) ? "Saisissez une adresse web (https://…)." : null;
        },
      },
      {
        name: "key",
        type: "password",
        label: "Clé API",
        autoComplete: "new-password",
        description: saved.hasKey
          ? "Clé enregistrée. Laisser vide pour la garder."
          : "Rangée dans le trousseau de ce poste ; Alfred ne l’affiche jamais. Vide pour une API sans clé.",
      },
    ] as FormField[],
    onSubmit: async (entered) => {
      if (entered.provider === ALFRED) return;
      const preset = PROVIDERS.find((provider) => provider.id === entered.provider)?.baseUrl ?? "";
      const api = { baseUrl: String(entered.baseUrl ?? "").trim() || preset, key: String(entered.key ?? "") };
      const models = await list(api);
      if (!models.ok && models.reason !== "unlisted") throw new Error(models.message ?? "L’API ne répond pas.");
      result = { api, models };
    },
  });
  if (!values) return null;
  if (values.provider === ALFRED) return ALFRED;
  return result ?? null;
}

/** Étape « Modèle » : dans la liste de l’API, ou saisi ; essayé avant d’être rangé. */
async function askRemoteModel(
  openForm: OpenFormFunction,
  title: string,
  models: ModelList,
  current: string,
  save: (model: string) => Promise<void>,
): Promise<boolean> {
  const listed = models.ok && models.models.length > 0;
  const field: FormField = listed
    ? {
        name: "model",
        type: "combobox",
        label: "Modèle",
        isRequired: true,
        allowsCustomValue: true,
        items: models.models.map((model) => ({ id: model, label: model })),
        description: models.filtered
          ? "Les modèles de l’API pour cette fonctionnalité. Un autre nom se saisit aussi."
          : "Les modèles de l’API. Un autre nom se saisit aussi.",
      }
    : {
        name: "model",
        label: "Modèle",
        isRequired: true,
        autoComplete: "off",
        description: models.message ?? "Saisissez le nom du modèle.",
      };
  const values = await openForm({
    title,
    description: "Alfred essaie l’API avec ce modèle avant de l’enregistrer.",
    submitLabel: "Enregistrer",
    initialValues: { model: current || null },
    fields: [field],
    onSubmit: async (entered) => {
      const model = String(entered.model ?? "").trim();
      if (!model) throw new Error("Choisissez un modèle.");
      await save(model);
    },
  });
  return Boolean(values);
}

/** Essaie puis lève l’erreur du service, pour que la modale reste ouverte. */
async function tried(args: Record<string, unknown>) {
  const result = await testProvider(args);
  if (!result.ok) throw new Error(result.message);
}

/** Configure le réglage par défaut : cet ordinateur, ou une API (fournisseur, adresse, clé ; pas de modèle). */
export async function configureDefault(openForm: OpenFormFunction, providers: AiProviders | undefined) {
  const fallback = providers?.default;
  const service = providers?.service ?? null;
  const mode = await askMode(
    openForm,
    "Réglage par défaut",
    "Il s’applique à chaque fonctionnalité qui n’a pas son propre réglage.",
    [
      {
        value: "local",
        label: "Sur cet ordinateur",
        description: "Des modèles téléchargés : rien ne quitte l’ordinateur.",
      },
      {
        value: "remote",
        label: "Par une API",
        description: "Un fournisseur et sa clé, saisis une fois. Chaque fonctionnalité y choisit son modèle.",
      },
    ],
    fallback?.effective === "local" ? "local" : "remote",
  );
  if (!mode) return;
  if (mode === "local") {
    await setDefaultProvider({ mode: "local" });
    notify({ title: "Par défaut : sur cet ordinateur", tone: "success" });
    return;
  }
  const chosen = await askApi(
    openForm,
    "Réglage par défaut : API",
    { baseUrl: fallback?.baseUrl ?? "", hasKey: fallback?.hasKey ?? false },
    service?.name ?? null,
    (api) => listModels({ capability: "default", mode: "remote", baseUrl: api.baseUrl, key: api.key || undefined }),
  );
  if (!chosen) return;
  if (chosen === ALFRED) {
    await setDefaultProvider({ mode: "managed" });
    notify({ title: `Par défaut : ${service?.name ?? "service IA d’Alfred"}`, tone: "success" });
    return;
  }
  await setDefaultProvider({
    mode: "remote",
    remote: { baseUrl: chosen.api.baseUrl, model: "" },
    ...(chosen.api.key ? { key: chosen.api.key } : {}),
  });
  notify({
    title: `Par défaut : ${providerName(chosen.api.baseUrl)}`,
    description: "Chaque fonctionnalité y choisit son modèle : « Configurer… » sur sa ligne.",
    tone: "success",
  });
}

/** Les étapes API d’une cible, jusqu’au modèle. `save` range le choix (fonctionnalité ou module). */
async function configureApi(
  openForm: OpenFormFunction,
  target: Target,
  saved: { baseUrl: string; model: string; hasKey: boolean },
  alfred: string | null,
  saveManaged: () => Promise<void>,
  save: (api: Api, model: string) => Promise<void>,
) {
  const chosen = await askApi(openForm, `${target.label} : API`, saved, alfred, (api) =>
    listModels({
      capability: target.capability,
      module: target.module,
      mode: "remote",
      baseUrl: api.baseUrl,
      key: api.key || undefined,
    }),
  );
  if (!chosen) return;
  if (chosen === ALFRED) {
    await saveManaged();
    notify({ title: `${target.label} : ${alfred}`, tone: "success" });
    return;
  }
  const sameApi = hostOf(chosen.api.baseUrl) === hostOf(saved.baseUrl);
  await askRemoteModel(
    openForm,
    `${target.label} : modèle`,
    chosen.models,
    sameApi ? saved.model : "",
    async (model) => {
      await tried({
        capability: target.capability,
        module: target.module,
        mode: "remote",
        baseUrl: chosen.api.baseUrl,
        model,
        key: chosen.api.key || undefined,
      });
      await save(chosen.api, model);
      notify({ title: `${target.label} : ${model} chez ${providerName(chosen.api.baseUrl)}`, tone: "success" });
    },
  );
}

/** Configure une fonctionnalité : comme le réglage par défaut, sur cet ordinateur (un modèle), ou par son API. */
export async function configureFeature(
  openForm: OpenFormFunction,
  feature: FeatureStatus,
  local: LocalModels | undefined,
  providers: AiProviders | undefined,
) {
  const target = { capability: feature.capability, label: feature.label };
  const hasLocal = Boolean(local?.available && local.options.length);
  const fallback = providers?.default;
  const service = feature.service ? (providers?.service?.name ?? feature.service.name) : null;
  const mode = await askMode(
    openForm,
    feature.label,
    "Où cette fonctionnalité tourne. Les modules qui recommandent un autre modèle gardent le leur.",
    [
      {
        value: "default",
        label: "Comme le réglage par défaut",
        description: `Aujourd’hui : ${describeDefault(providers).toLowerCase()}.`,
      },
      ...(hasLocal
        ? [
            {
              value: "local",
              label: "Sur cet ordinateur",
              description: "Un modèle téléchargé : rien ne quitte l’ordinateur.",
            },
          ]
        : []),
      {
        value: "remote",
        label: "Par une API",
        description: "Un fournisseur, sa clé et le modèle de cette fonctionnalité.",
      },
    ],
    feature.mode === "managed" ? "remote" : feature.mode,
  );
  if (!mode) return;
  if (mode === "local" || (mode === "default" && fallback?.effective === "local")) {
    if (!local || !hasLocal) {
      await setProvider({ capability: feature.capability, mode });
      notify({ title: `${feature.label} : enregistré`, tone: "success" });
      return;
    }
    await askLocalModel(openForm, target, local, async () => {
      await setProvider({ capability: feature.capability, mode });
    });
    return;
  }
  if (mode === "default") {
    if (fallback?.effective === "remote") {
      // Le fournisseur par défaut : il reste à choisir le modèle de cette fonctionnalité dans sa liste.
      const models = await listModels({ capability: feature.capability, mode: "default" });
      await askRemoteModel(
        openForm,
        `${feature.label} : modèle chez ${providerName(fallback.baseUrl)}`,
        models,
        feature.defaultModel,
        async (model) => {
          await tried({ capability: feature.capability, mode: "default", model });
          await setProvider({ capability: feature.capability, mode: "default", defaultModel: model });
          notify({ title: `${feature.label} : ${model} chez ${providerName(fallback.baseUrl)}`, tone: "success" });
        },
      );
      return;
    }
    await setProvider({ capability: feature.capability, mode: "default" });
    notify({ title: `${feature.label} : comme le réglage par défaut`, tone: "success" });
    return;
  }
  await configureApi(
    openForm,
    target,
    { baseUrl: feature.baseUrl, model: feature.model, hasKey: feature.hasKey },
    service,
    async () => {
      await setProvider({ capability: feature.capability, mode: "managed" });
    },
    async (api, model) => {
      await setProvider({
        capability: feature.capability,
        mode: "remote",
        remote: { baseUrl: api.baseUrl, model, voice: feature.voice },
        ...(api.key ? { key: api.key } : {}),
      });
    },
  );
}

/** Ce que propose le module, en une phrase. */
export function describeRecommended(step: AiSetupStep): string | null {
  const recommended = step.recommended;
  if (!recommended) return null;
  if (recommended.mode === "local")
    return `le modèle de cet ordinateur${recommended.model ? ` (${recommended.model})` : ""}`;
  return `${recommended.model} chez ${recommended.host}`;
}

/** Le choix « suivre le réglage général », avec le modèle qu’il donne : « Comme le réglage général (Parakeet Ultra) ». */
export function generalLabel(step: AiSetupStep): string {
  return step.general.model ? `Comme le réglage général (${step.general.model})` : "Comme le réglage général";
}

/** Ce que donne le réglage de la fonctionnalité, en une phrase. */
export function describeGeneral(step: AiSetupStep): string {
  const general = step.general;
  if (general.provider === "local")
    return general.model ? `${general.model}, sur cet ordinateur` : "sur cet ordinateur";
  if (general.provider && general.model) return `${general.model} chez ${general.host}`;
  return "rien d’utilisable pour l’instant";
}

/**
 * Configure une fonctionnalité pour un module : comme proposé par le module, comme le réglage de la fonctionnalité,
 * sur cet ordinateur, ou par une API (avec la liste des modèles), et le service par défaut du module s’il en a un.
 */
export async function configureModule(
  openForm: OpenFormFunction,
  step: AiSetupStep,
  moduleName: string,
  local: LocalModels | undefined,
  onSaved?: (steps: AiSetupStep[]) => void,
) {
  const target = { capability: step.capability, label: step.label, module: step.module };
  const recommended = describeRecommended(step);
  const hasLocal = Boolean(local?.available && local.options.length);
  const save = async (args: Record<string, unknown>) => {
    const result = await setModuleProvider({ module: step.module, capability: step.capability, ...args });
    onSaved?.(result.steps);
  };
  const options = [
    recommended
      ? {
          value: "auto",
          label: "Comme proposé par le module",
          description:
            step.recommended?.mode === "remote"
              ? `${recommended}, recommandé par son éditeur : vos données y sont envoyées.`
              : `${recommended}, recommandé par son éditeur.`,
        }
      : {
          value: "auto",
          label: generalLabel(step),
          description: `Aujourd’hui : ${describeGeneral(step)}.`,
        },
    ...(recommended
      ? [
          {
            value: "capability",
            label: generalLabel(step),
            description: `Aujourd’hui : ${describeGeneral(step)}.`,
          },
        ]
      : []),
    ...(hasLocal
      ? [
          {
            value: "local",
            label: "Sur cet ordinateur",
            description: "Un modèle téléchargé : rien ne quitte l’ordinateur.",
          },
        ]
      : []),
    {
      value: "remote",
      label: "Par une API",
      description: "Un fournisseur, sa clé et le modèle, pour ce module seulement.",
    },
    ...(step.publisher
      ? [
          {
            value: "publisher",
            label: "Service par défaut du module",
            description: `${step.publisher.model} chez ${step.publisher.host}.`,
          },
        ]
      : []),
  ];
  const mode = await askMode(
    openForm,
    `${moduleName} : ${step.label}`,
    step.help || "Le choix vaut pour ce module seulement.",
    options,
    step.choice.mode,
  );
  if (!mode) return;
  if (mode === "local") {
    if (local && hasLocal) {
      await askLocalModel(openForm, target, local, () => save({ mode: "local" }));
    } else {
      await save({ mode: "local" });
    }
    return;
  }
  if (mode !== "remote") {
    await save({ mode });
    notify({ title: `${moduleName} : ${options.find((option) => option.value === mode)?.label}`, tone: "success" });
    return;
  }
  await configureApi(
    openForm,
    target,
    { baseUrl: step.choice.baseUrl, model: step.choice.model, hasKey: step.choice.hasKey },
    null,
    async () => {},
    async (api, model) => {
      await save({ mode: "remote", remote: { baseUrl: api.baseUrl, model }, ...(api.key ? { key: api.key } : {}) });
    },
  );
}
