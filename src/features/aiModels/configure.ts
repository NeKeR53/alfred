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
import { messages } from "../../i18n";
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
export const FILE = "file";
/** Kokoro, une voix dont les fichiers s’indiquent à la main. */
export const KOKORO = "kokoro";

/** Où une configuration est rangée : le réglage d’une fonctionnalité, ou celui d’un module. */
export interface Target {
  capability: string;
  label: string;
  module?: string;
}

/** Une option de modèle local, en une ligne : nom, taille, téléchargé ou non. */
function localOptionLabel(option: LocalOption): string {
  const t = messages().aiModels.configure;
  const size = option.bytes ? ` · ${formatSize(option.bytes)}` : "";
  const state = option.installed ? t.downloaded : t.toDownload;
  return `${option.label}${size} · ${state}${option.recommended ? t.recommended : ""}`;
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
  const t = messages().aiModels.configure;
  if (fallback.effective === "managed" && providers?.service) return `API · ${providers.service.name}`;
  if (fallback.effective === "remote")
    return `API · ${providerName(fallback.baseUrl)}${fallback.hasKey ? "" : t.noKey}`;
  return t.local;
}

/** Étape « Où ça tourne ». */
async function askMode(
  openForm: OpenFormFunction,
  title: string,
  description: string,
  options: { value: string; label: string; description?: string }[],
  current: string,
): Promise<string | null> {
  const t = messages().aiModels.configure;
  const values = await openForm({
    title,
    description,
    submitLabel: t.continue,
    initialValues: { mode: options.some((option) => option.value === current) ? current : options[0]?.value },
    fields: [{ name: "mode", type: "radio", label: t.where, isRequired: true, options }],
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
  const t = messages().aiModels.configure;
  const options = local.options.map((option) => ({ id: option.id, label: localOptionLabel(option) }));
  if (target.capability === "transcription" && !options.some((option) => option.id === FILE))
    options.push({ id: FILE, label: t.localFile });
  const current = chosenLocal(local)?.id ?? local.options.find((option) => option.recommended)?.id ?? null;
  const values = await openForm({
    title: t.localTitle(target.label),
    description: target.module ? t.localModuleDescription : t.localDescription,
    submitLabel: t.save,
    initialValues: { model: current },
    fields: [{ name: "model", type: "select", label: t.model, isRequired: true, options }],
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
          title: t.downloadStarted(option.label),
          description: t.downloadStartedDescription(formatSize(option.bytes)),
          tone: "info",
        });
      } else {
        notify({ title: t.labeled(target.label, option?.label ?? model), tone: "success" });
      }
    },
  });
  if (!values) return false;
  if (values.model === KOKORO) return configureKokoro(openForm, local);
  if (values.model === FILE) return configureFile(openForm, target.capability, save);
  return true;
}

/** Un fichier de modèle déjà sur cet ordinateur, indiqué par son chemin (dictée). */
export async function configureFile(
  openForm: OpenFormFunction,
  capability: string,
  save: () => Promise<void> = async () => {},
): Promise<boolean> {
  const t = messages().aiModels.configure;
  const file = await openForm({
    title: t.fileTitle,
    description: t.fileDescription,
    submitLabel: t.save,
    fields: [
      {
        name: "path",
        label: t.filePath,
        isRequired: true,
        placeholder: "~/models/ggml-large-v3-turbo.bin",
        autoComplete: "off",
      },
    ],
    onSubmit: async (entered) => {
      await save();
      await chooseLocalModel(capability, FILE, String(entered.path));
      notify({ title: t.fileSaved, tone: "success" });
    },
  });
  return Boolean(file);
}

/** Kokoro : ses fichiers, indiqués à la main (rien à télécharger par Alfred). */
export async function configureKokoro(openForm: OpenFormFunction, local: LocalModels): Promise<boolean> {
  const paths = local.kokoro;
  const t = messages().aiModels.configure;
  const values = await openForm({
    title: t.kokoroTitle,
    description: t.kokoroDescription,
    submitLabel: t.save,
    initialValues: { python: paths?.python ?? "", model: paths?.model ?? "", voices: paths?.voices ?? "" },
    fields: [
      {
        name: "python",
        label: t.kokoroPython,
        isRequired: true,
        autoComplete: "off",
        description: t.kokoroPythonDescription,
      },
      {
        name: "model",
        label: t.kokoroModel,
        isRequired: true,
        autoComplete: "off",
        description: t.kokoroFile("kokoro-v1.0.onnx"),
      },
      {
        name: "voices",
        label: t.kokoroVoices,
        isRequired: true,
        autoComplete: "off",
        description: t.kokoroFile("voices-v1.0.bin"),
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
      notify({ title: t.kokoroTitle, tone: "success" });
    },
  });
  return Boolean(values);
}

/** Ce qu’il faut pour appeler une API. */
export interface Api {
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
  const t = messages().aiModels.configure;
  const providers = [
    ...(alfred ? [{ id: ALFRED, label: alfred }] : []),
    ...PROVIDERS.map((provider) => ({ id: provider.id, label: provider.label })),
    { id: "other", label: t.otherProvider },
  ];
  const presets = PROVIDERS.map((provider) => t.labeled(provider.label, hostOf(provider.baseUrl))).join(", ");
  const values = await openForm({
    title,
    description: t.apiDescription,
    submitLabel: t.continue,
    initialValues: {
      provider: saved.baseUrl ? providerOf(saved.baseUrl) : alfred ? ALFRED : "openai",
      baseUrl: saved.baseUrl && providerOf(saved.baseUrl) === "other" ? saved.baseUrl : "",
      key: "",
    },
    fields: [
      { name: "provider", type: "select", label: t.provider, isRequired: true, options: providers },
      {
        name: "baseUrl",
        type: "url",
        label: t.address,
        placeholder: "https://api.example.com/v1",
        autoComplete: "off",
        description: t.addressDescription(presets),
        validate: (value, values) => {
          const text = String(value ?? "").trim();
          if (values.provider === "other" && !text) return t.addressMissing;
          return text && !/^https?:\/\/\S+$/i.test(text) ? t.addressInvalid : null;
        },
      },
      {
        name: "key",
        type: "password",
        label: t.key,
        autoComplete: "new-password",
        description: saved.hasKey ? t.keySaved : t.keyDescription,
      },
    ] as FormField[],
    onSubmit: async (entered) => {
      if (entered.provider === ALFRED) return;
      const preset = PROVIDERS.find((provider) => provider.id === entered.provider)?.baseUrl ?? "";
      const api = { baseUrl: String(entered.baseUrl ?? "").trim() || preset, key: String(entered.key ?? "") };
      const models = await list(api);
      if (!models.ok && models.reason !== "unlisted") throw new Error(models.message ?? t.apiNoAnswer);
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
  const t = messages().aiModels.configure;
  const listed = models.ok && models.models.length > 0;
  const field: FormField = listed
    ? {
        name: "model",
        type: "combobox",
        label: t.model,
        isRequired: true,
        allowsCustomValue: true,
        items: models.models.map((model) => ({ id: model, label: model })),
        description: models.filtered ? t.listedFiltered : t.listed,
      }
    : {
        name: "model",
        label: t.model,
        isRequired: true,
        autoComplete: "off",
        description: models.message ?? t.enterModel,
      };
  const values = await openForm({
    title,
    description: t.remoteModelDescription,
    submitLabel: t.save,
    initialValues: { model: current || null },
    fields: [field],
    onSubmit: async (entered) => {
      const model = String(entered.model ?? "").trim();
      if (!model) throw new Error(t.chooseModel);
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
  const t = messages().aiModels.configure;
  const mode = await askMode(
    openForm,
    t.defaultTitle,
    t.defaultDescription,
    [
      { value: "local", label: t.local, description: t.defaultLocalDescription },
      { value: "remote", label: t.byApi, description: t.defaultApiDescription },
    ],
    fallback?.effective === "local" ? "local" : "remote",
  );
  if (!mode) return;
  if (mode === "local") {
    await setDefaultProvider({ mode: "local" });
    notify({ title: t.defaultLocalSaved, tone: "success" });
    return;
  }
  const chosen = await askApi(
    openForm,
    t.defaultApiTitle,
    { baseUrl: fallback?.baseUrl ?? "", hasKey: fallback?.hasKey ?? false },
    service?.name ?? null,
    (api) => listModels({ capability: "default", mode: "remote", baseUrl: api.baseUrl, key: api.key || undefined }),
  );
  if (!chosen) return;
  if (chosen === ALFRED) {
    await setDefaultProvider({ mode: "managed" });
    notify({ title: t.defaultSaved(service?.name ?? t.alfredService), tone: "success" });
    return;
  }
  await setDefaultProvider({
    mode: "remote",
    remote: { baseUrl: chosen.api.baseUrl, model: "" },
    ...(chosen.api.key ? { key: chosen.api.key } : {}),
  });
  notify({
    title: t.defaultSaved(providerName(chosen.api.baseUrl)),
    description: t.defaultApiSavedDescription,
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
  const t = messages().aiModels.configure;
  const chosen = await askApi(openForm, t.apiTitle(target.label), saved, alfred, (api) =>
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
    notify({ title: t.labeled(target.label, String(alfred)), tone: "success" });
    return;
  }
  const sameApi = hostOf(chosen.api.baseUrl) === hostOf(saved.baseUrl);
  await askRemoteModel(
    openForm,
    t.modelTitle(target.label),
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
      notify({ title: t.savedAt(target.label, model, providerName(chosen.api.baseUrl)), tone: "success" });
    },
  );
}

/** Range l’API d’une fonctionnalité, son modèle, et la clé saisie s’il y en a une. */
export const saveOnline = (feature: FeatureStatus, api: Api, model: string) =>
  setProvider({
    capability: feature.capability,
    mode: "remote",
    remote: { baseUrl: api.baseUrl, model, voice: feature.voice },
    ...(api.key ? { key: api.key } : {}),
  });

/** Les étapes API d’une fonctionnalité : toute adresse, le service d’Alfred compris. */
export const configureOnline = (openForm: OpenFormFunction, feature: FeatureStatus, label: string) =>
  configureApi(
    openForm,
    { capability: feature.capability, label },
    { baseUrl: feature.baseUrl, model: feature.model, hasKey: feature.hasKey },
    feature.service?.name ?? null,
    async () => {
      await setProvider({ capability: feature.capability, mode: "managed" });
    },
    async (api, model) => {
      await saveOnline(feature, api, model);
    },
  );

/** Le modèle d’une API déjà jointe, dans sa liste ou saisi ; essayé avant d’être rangé. Faux : modale fermée. */
export function chooseOnlineModel(
  openForm: OpenFormFunction,
  feature: FeatureStatus,
  label: string,
  api: Api,
  models: ModelList,
): Promise<boolean> {
  const t = messages().aiModels.configure;
  const provider = providerName(api.baseUrl);
  return askRemoteModel(openForm, t.modelAtTitle(label, provider), models, feature.model, async (model) => {
    await tryOnline(feature.capability, api, model);
    await saveOnline(feature, api, model);
    notify({ title: t.savedAt(label, model, provider), tone: "success" });
  });
}

/** Essaie une API et son modèle ; lève l’erreur du service. */
export const tryOnline = (capability: string, api: Api, model: string) =>
  tried({ capability, mode: "remote", baseUrl: api.baseUrl, model, key: api.key || undefined });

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
  const t = messages().aiModels.configure;
  const mode = await askMode(
    openForm,
    feature.label,
    t.featureDescription,
    [
      { value: "default", label: t.sameAsDefault, description: t.todayDefault(describeDefault(providers)) },
      ...(hasLocal ? [{ value: "local", label: t.local, description: t.localOneDescription }] : []),
      { value: "remote", label: t.byApi, description: t.featureApiDescription },
    ],
    feature.mode === "managed" ? "remote" : feature.mode,
  );
  if (!mode) return;
  if (mode === "local" || (mode === "default" && fallback?.effective === "local")) {
    if (!local || !hasLocal) {
      await setProvider({ capability: feature.capability, mode });
      notify({ title: t.saved(feature.label), tone: "success" });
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
        t.modelAtTitle(feature.label, providerName(fallback.baseUrl)),
        models,
        feature.defaultModel,
        async (model) => {
          await tried({ capability: feature.capability, mode: "default", model });
          await setProvider({ capability: feature.capability, mode: "default", defaultModel: model });
          notify({ title: t.savedAt(feature.label, model, providerName(fallback.baseUrl)), tone: "success" });
        },
      );
      return;
    }
    await setProvider({ capability: feature.capability, mode: "default" });
    notify({ title: t.savedDefault(feature.label), tone: "success" });
    return;
  }
  await configureOnline(
    openForm,
    service && feature.service ? { ...feature, service: { ...feature.service, name: service } } : feature,
    feature.label,
  );
}

/** Ce que propose le module, en une phrase. */
export function describeRecommended(step: AiSetupStep): string | null {
  const recommended = step.recommended;
  if (!recommended) return null;
  const t = messages().aiModels.configure;
  if (recommended.mode === "local") return t.recommendedLocal(recommended.model);
  return t.modelAt(recommended.model, String(recommended.host));
}

/** Le choix « suivre le réglage général », avec le modèle qu’il donne : « Comme le réglage général (Parakeet Ultra) ». */
function generalLabel(step: AiSetupStep): string {
  return messages().aiModels.configure.sameAsGeneral(step.general.model ?? "");
}

/** Ce que donne le réglage de la fonctionnalité, en une phrase. */
function describeGeneral(step: AiSetupStep): string {
  const general = step.general;
  const t = messages().aiModels.configure;
  if (general.provider === "local") return t.generalLocal(general.model ?? "");
  if (general.provider && general.model) return t.modelAt(general.model, String(general.host));
  return t.generalNothing;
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
  const t = messages().aiModels.configure;
  const save = async (args: Record<string, unknown>) => {
    const result = await setModuleProvider({ module: step.module, capability: step.capability, ...args });
    onSaved?.(result.steps);
  };
  const options = [
    recommended
      ? {
          value: "auto",
          label: t.asProposed,
          description:
            step.recommended?.mode === "remote" ? t.recommendedRemote(recommended) : t.recommendedBy(recommended),
        }
      : { value: "auto", label: generalLabel(step), description: t.today(describeGeneral(step)) },
    ...(recommended
      ? [{ value: "capability", label: generalLabel(step), description: t.today(describeGeneral(step)) }]
      : []),
    ...(hasLocal ? [{ value: "local", label: t.local, description: t.localOneDescription }] : []),
    { value: "remote", label: t.byApi, description: t.moduleApiDescription },
    ...(step.publisher
      ? [
          {
            value: "publisher",
            label: t.publisher,
            description: `${t.modelAt(step.publisher.model, step.publisher.host)}.`,
          },
        ]
      : []),
  ];
  const mode = await askMode(
    openForm,
    t.labeled(moduleName, step.label),
    step.help || t.moduleOnly,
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
    notify({
      title: t.labeled(moduleName, String(options.find((option) => option.value === mode)?.label)),
      tone: "success",
    });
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
