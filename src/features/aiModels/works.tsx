/**
 * Les travaux de l’IA « ici ou en ligne » : une seule ligne et un seul état, pour Réglages › Voix et Réglages › Modèles.
 * Une ligne dit où le travail se fait, puis avec quel modèle, ou ce qui manque : un téléchargement, une clé.
 *
 * Chargement : la dernière valeur connue d’abord ; `ai.providers` et `ai.localModels` se lisent ensemble, sur ce poste.
 * Aucun appel au service en ligne avant un geste : sa liste de modèles se lit quand on ouvre le menu, une fois. Un travail ne change de place que si l’utilisateur le demande, et,
 * avec une nouvelle clé, seulement si elle marche. La clé ne passe que dans la commande : ni gardée, ni montrée, ni écrite.
 */
import { Cloud, Download, KeyRound, Laptop } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { KeyForm, type PlaceSetting, type SettingPlaceDetail, useOpenForm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { formatSize } from "../space/BackupsSection";
import {
  AI_EVENTS,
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
  providerOf,
  readLocalModels,
  readProviders,
  setProvider,
} from "./api";
import {
  type Api,
  chooseOnlineModel,
  chosenLocal,
  configureFile,
  configureKokoro,
  configureOnline,
  FILE,
  KOKORO,
  saveOnline,
  tryOnline,
} from "./configure";

/** Entrée « Autre service… » du choix du service, et « Autres modèles… » du menu. */
const OTHER = "other";
const MORE = "__more";

const listKey = (capability: string, baseUrl: string) => `${capability}@${baseUrl}`;

/** Ce que la ligne dit du travail. */
export interface WorkText {
  id: string;
  label: string;
  description: string;
  icon: ReactNode;
}

const here = listIcon(Laptop);
const online = listIcon(Cloud);

/** Le modèle local de la ligne : celui choisi, sinon celui qu’Alfred conseille. */
const localOf = (local: LocalModels | undefined): LocalOption | undefined =>
  chosenLocal(local) ?? local?.options.find((option) => option.recommended);

/** Le modèle local n’est pas encore sur l’ordinateur. Kokoro s’installe à la main : rien à télécharger. */
const missingLocal = (local: LocalModels | undefined): LocalOption | undefined => {
  const option = localOf(local);
  return option && !option.installed && option.id !== KOKORO ? option : undefined;
};

/** Une API sans clé marche seulement à une adresse à soi (Ollama, proxy) ; un fournisseur connu en demande une. */
const needsKey = (api: { baseUrl: string; hasKey: boolean }) => !api.hasKey && providerOf(api.baseUrl) !== OTHER;

/** Une adresse dont la clé est déjà connue : celle du réglage par défaut, sinon celle d’un autre travail. */
const knownApi = (providers: AiProviders) =>
  [providers.default, ...providers.providers].find((one) => one.baseUrl && one.hasKey)?.baseUrl;

/**
 * Le modèle à prendre sans le demander : le seul de la liste, ou, pour la transcription, un modèle qui donne aussi les
 * instants de la parole (réunions). Sinon l’utilisateur choisit.
 */
function obviousModel(capability: string, { filtered, models }: ModelList): string | undefined {
  if (!filtered) return undefined;
  if (models.length === 1) return models[0];
  if (capability !== "transcription") return undefined;
  return models.find((model) => /whisper/i.test(model)) ?? models.find((model) => /voxtral.*latest/i.test(model));
}

export function useWorks() {
  const [providers, setProviders] = useLastKnown<AiProviders | undefined>("ia/fournisseurs", undefined);
  const [locals, setLocals] = useLastKnown<LocalModels[] | undefined>("ia/modeles-locaux", undefined);
  const [errors, setErrors] = useState<{ providers?: string; locals?: string }>({});
  /** Le travail dont on demande la clé, et le service choisi. */
  const [asking, setAsking] = useState<{ capability: string; service: string }>();
  /** La place demandée, tant que le geste n’est pas fini : y renoncer remontre la place réelle. */
  const [moving, setMoving] = useState<{ capability: string; place: string }>();
  /** Le travail dont on lit la liste des modèles en ligne. */
  const [reading, setReading] = useState<string>();
  /** « Autres modèles… » attend cette liste : la ligne le dit, son menu est fermé. */
  const [waiting, setWaiting] = useState<string>();
  /** Les listes déjà lues, par travail et par adresse. Une liste muette n’y entre pas : elle se redemande. */
  const [lists, setLists] = useState<Record<string, ModelList>>({});
  const openForm = useOpenForm();
  const t = useT();
  const p = t.aiModels.place;

  const load = async () => {
    const read = async <T,>(name: "providers" | "locals", ask: () => Promise<T>, keep: (value: T) => void) => {
      let message: string | undefined;
      try {
        keep(await ask());
      } catch (failure) {
        message = errorMessage(failure);
      }
      setErrors((current) => ({ ...current, [name]: message }));
    };
    await Promise.all([read("providers", readProviders, setProviders), read("locals", readLocalModels, setLocals)]);
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture ; le cœur annonce la suite.
  useEffect(() => {
    void load();
    const stops = [
      ...AI_EVENTS.map((event) => onNativeEvent(event, () => void load())),
      // Pendant un téléchargement, l’avancement arrive chaque seconde : seule la ligne change, sans relecture.
      onNativeEvent("ai:local", (payload) => {
        const news = (payload ?? {}) as { capability?: string; downloading?: LocalModels["downloading"] };
        const { capability, downloading } = news;
        if (!capability || !downloading) return void load();
        setLocals((all) => all?.map((local) => (local.capability === capability ? { ...local, downloading } : local)));
      }),
      onCoreCatchUp(load),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, []);

  const keepFeature = (feature: FeatureStatus) =>
    setProviders(
      (all) =>
        all && {
          ...all,
          providers: all.providers.map((one) => (one.capability === feature.capability ? feature : one)),
        },
    );
  const keepLocal = (local: LocalModels) =>
    setLocals((all) => all?.map((one) => (one.capability === local.capability ? local : one)));

  /** Une action hors d’une valeur de la ligne : son échec se dit ici. */
  const run = (work: () => Promise<unknown>, failure?: string) =>
    void work().catch((error) =>
      notify({ title: failure ?? t.aiModels.notSaved, description: errorMessage(error), tone: "error" }),
    );

  /** Joint l’API, prend son modèle, l’essaie, puis range. Faux : l’utilisateur a renoncé. Rejette si l’API refuse. */
  const goOnline = async (feature: FeatureStatus, label: string, api: Api): Promise<boolean> => {
    const { capability } = feature;
    const models = await listModels({
      capability,
      mode: "remote",
      baseUrl: api.baseUrl,
      ...(api.key ? { key: api.key } : {}),
    });
    if (!models.ok && models.reason !== "unlisted")
      throw new Error(models.message ?? messages().aiModels.configure.apiNoAnswer);
    const same = hostOf(api.baseUrl) === hostOf(feature.baseUrl);
    const model = (same && feature.model) || obviousModel(capability, models);
    if (!model) {
      const saved = await chooseOnlineModel(openForm, same ? feature : { ...feature, model: "" }, label, api, models);
      if (saved) await load();
      return saved;
    }
    await tryOnline(capability, api, model);
    keepFeature(await saveOnline(feature, api, model));
    return true;
  };

  /** L’utilisateur change la place. Rejette si le cœur refuse. */
  const move = async (feature: FeatureStatus, label: string, place: string) => {
    const { capability } = feature;
    if (place === "here") {
      setAsking(undefined);
      if (feature.effective !== "local") keepFeature(await setProvider({ capability, mode: "local" }));
      return;
    }
    if (feature.effective !== "local") return;
    // Son API d’avant est complète : elle revient telle quelle.
    if (feature.baseUrl && feature.model && !needsKey(feature)) {
      keepFeature(await saveOnline(feature, { baseUrl: feature.baseUrl, key: "" }, feature.model));
      return;
    }
    if (feature.service) {
      keepFeature(await setProvider({ capability, mode: "managed" }));
      return;
    }
    const baseUrl = providers && knownApi(providers);
    if (!baseUrl) {
      setAsking({ capability, service: feature.baseUrl ? providerOf(feature.baseUrl) : PROVIDERS[0].id });
      return;
    }
    // Une clé déjà connue ne se redemande pas ; si elle est refusée, la ligne propose d’en donner une autre.
    try {
      await goOnline(feature, label, { baseUrl, key: "" });
    } catch (error) {
      setAsking({ capability, service: providerOf(baseUrl) });
      notify({ title: t.aiModels.notSaved, description: errorMessage(error), tone: "error" });
    }
  };

  /** La liste du service, lue une fois. Une liste muette ne retire rien : le modèle actuel reste, un nom se saisit. */
  const readModels = async ({ capability, baseUrl }: FeatureStatus): Promise<ModelList> => {
    const key = listKey(capability, baseUrl);
    const known = lists[key];
    if (known) return known;
    setReading(capability);
    const models = await listModels({ capability, mode: "remote", baseUrl }).catch(
      (error): ModelList => ({ ok: false, models: [], message: errorMessage(error) }),
    );
    setReading((current) => (current === capability ? undefined : current));
    if (models.ok) setLists((all) => ({ ...all, [key]: models }));
    return models;
  };

  /** Un modèle pris dans le menu : essayé avant d’être rangé. Rejette si le service refuse. */
  const takeOnline = async (feature: FeatureStatus, model: string) => {
    if (model === feature.effectiveModel) return;
    const api = { baseUrl: feature.baseUrl, key: "" };
    await tryOnline(feature.capability, api, model);
    keepFeature(await saveOnline(feature, api, model));
  };

  const moreModels = async (feature: FeatureStatus, label: string) => {
    const api = { baseUrl: feature.baseUrl, key: "" };
    setWaiting(feature.capability);
    const models = await readModels(feature);
    setWaiting(undefined);
    if (await chooseOnlineModel(openForm, feature, label, api, models)) await load();
  };

  const takeLocal = async (local: LocalModels, id: string) => {
    const option = local.options.find((one) => one.id === id);
    if (id === KOKORO && !option?.installed) return void (await configureKokoro(openForm, local));
    // Le fichier indiqué à la main sert déjà : le choisir de nouveau ne change rien.
    if (id === FILE) return;
    keepLocal(await chooseLocalModel(local.capability, id));
    if (option && !option.installed) keepLocal(await downloadLocalModel(local.capability, id));
  };

  const askKey = (feature: FeatureStatus) => {
    const service = feature.baseUrl ? providerOf(feature.baseUrl) : PROVIDERS[0].id;
    // Une adresse à soi se change dans sa modale : elle a une adresse en plus de sa clé.
    if (service === OTHER) return run(() => configureOnline(openForm, feature, feature.label).then(load));
    setAsking({ capability: feature.capability, service });
  };

  const onlineDetail = (feature: FeatureStatus, label: string): SettingPlaceDetail => {
    const own = feature.effective === "remote" && feature.via === "capability";
    if (feature.effective === "local" || (own && needsKey(feature)))
      return {
        type: "action",
        action: { id: "key", label: p.addKey, icon: listIcon(KeyRound), onPress: () => askKey(feature) },
      };
    const model = feature.effectiveModel ?? "";
    const others = (lists[listKey(feature.capability, feature.baseUrl)]?.models ?? []).filter((id) => id !== model);
    return {
      type: "menu",
      menu: {
        id: "model",
        label: p.model,
        value: model,
        options: [
          { options: [model, ...(own ? others : [])].map((id) => ({ id, label: id })) },
          ...(own ? [{ options: [{ id: MORE, label: p.moreModels }] }] : []),
        ],
        ...(own ? { onOpen: () => void readModels(feature), isLoading: reading === feature.capability } : {}),
        onChange: (id) => {
          if (id === MORE) return run(() => moreModels(feature, label));
          return takeOnline(feature, id);
        },
        footerAction: { label: own ? p.changeKey : p.ownKey, onPress: () => askKey(feature) },
      },
    };
  };

  const localDetail = (capability: string): SettingPlaceDetail | undefined => {
    const local = locals?.find((one) => one.capability === capability);
    if (!local) return undefined;
    if (local.downloading) {
      const { received, total } = local.downloading;
      return {
        type: "progress",
        value: received,
        max: total || undefined,
        text: total ? p.progress(formatSize(received), formatSize(total)) : t.aiModels.downloadingNow,
      };
    }
    const missing = missingLocal(local);
    if (missing)
      return {
        type: "action",
        action: {
          id: "download",
          label: (local.error ? p.retry : p.download)(formatSize(missing.bytes)),
          icon: listIcon(Download),
          onPress: () =>
            run(async () => keepLocal(await downloadLocalModel(capability, missing.id)), t.aiModels.downloadNotStarted),
        },
      };
    if (!local.options.length) return undefined;
    return {
      type: "menu",
      menu: {
        id: "model",
        label: p.model,
        value: chosenLocal(local)?.id ?? null,
        options: local.options.map((option) => ({
          id: option.id,
          label: option.label,
          ...(option.bytes ? { meta: formatSize(option.bytes) } : {}),
        })),
        onChange: (id) => takeLocal(local, id),
        ...(capability === "transcription"
          ? {
              footerAction: {
                label: t.aiModels.configure.localFile,
                onPress: () => run(() => configureFile(openForm, capability).then(load)),
              },
            }
          : {}),
      },
    };
  };

  /** La ligne d’un travail. Sans état lu, elle ne montre aucune place : l’appelant met la section en attente. */
  const row = (capability: string, text: WorkText): PlaceSetting | undefined => {
    const feature = providers?.providers.find((one) => one.capability === capability);
    if (!feature) return undefined;
    const hasLocal = feature.local.available;
    const isOnline = !hasLocal || feature.effective !== "local";
    const asked = asking?.capability === capability ? asking : undefined;
    const error = locals?.find((one) => one.capability === capability)?.error;
    const detail = asked ? undefined : isOnline ? onlineDetail(feature, text.label) : localDetail(capability);
    return {
      ...text,
      type: "place",
      description:
        waiting === capability
          ? p.reading
          : error && !isOnline
            ? t.aiModels.downloadFailed(error.message)
            : text.description,
      value: moving?.capability === capability ? moving.place : isOnline || asked ? "online" : "here",
      places: hasLocal
        ? [
            { id: "here", label: p.here, icon: here },
            { id: "online", label: p.online, icon: online },
          ]
        : [{ id: "online", label: p.alwaysOnline, icon: online }],
      onChange: (place) => {
        setMoving({ capability, place });
        run(() => move(feature, text.label, place).finally(() => setMoving(undefined)));
      },
      ...(detail ? { detail } : {}),
      ...(asked
        ? {
            below: (
              <KeyForm
                label={p.keyName}
                placeholder={p.keyPlaceholder}
                service={{
                  label: p.service,
                  value: asked.service,
                  options: [...PROVIDERS.map(({ id, label }) => ({ id, label })), { id: OTHER, label: p.otherService }],
                  onChange: (service) => {
                    if (service !== OTHER) return setAsking({ capability, service });
                    setAsking(undefined);
                    run(() => configureOnline(openForm, feature, text.label).then(load));
                  },
                }}
                submitLabel={p.tryKey}
                onSubmit={async (key) => {
                  const baseUrl = PROVIDERS.find((one) => one.id === asked.service)?.baseUrl ?? "";
                  if (!(await goOnline(feature, text.label, { baseUrl, key }))) return;
                  setAsking(undefined);
                  notify({ title: p.keyWorks, tone: "success" });
                }}
                cancelLabel={feature.effective !== "local" ? t.common.cancel : hasLocal ? p.stay : p.later}
                onCancel={() => setAsking(undefined)}
              />
            ),
          }
        : {}),
    };
  };

  return {
    isLoading: !providers && !errors.providers,
    error: errors.providers,
    localsError: errors.locals,
    locals,
    reload: load,
    row,
    local: (capability: string) => locals?.find((one) => one.capability === capability),
    /** Le modèle d’ici manque encore : la ligne le dit déjà. */
    isMissing: (capability: string) => {
      const feature = providers?.providers.find((one) => one.capability === capability);
      return feature?.effective === "local" && missingLocal(locals?.find((one) => one.capability === capability));
    },
    download: async (capability: string, model: string) => keepLocal(await downloadLocalModel(capability, model)),
  };
}
