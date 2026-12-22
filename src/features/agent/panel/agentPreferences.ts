import { useEffect, useState } from "react";
import { create } from "zustand";
import { messages } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
import { invoke } from "../../../lib/native";
import { effortLabel } from "../effort";
import {
  aliasName,
  type HarnessModel,
  knownModels,
  type LaunchedModel,
  listModels,
  PROVIDER_LABEL,
  type Provider,
} from "../harness";

/** Choix du modèle de l’agent : le harnais, l’un de ses modèles (absent : son modèle par défaut) et l’effort. */
export interface ModelChoice {
  provider: Provider;
  model?: string;
  effort?: string;
}

/** Modèles proposés dans les sélecteurs, par harnais ; absent pour un harnais : tous ses modèles sont proposés. */
export type ShownModels = Partial<Record<Provider, string[]>>;

/**
 * Préférences des agents enregistrées hors des choix par défaut, comme dans les réglages des agents de OneApp
 * (`agentSettings.ts`) : modèles affichés par harnais, modèle qui nomme les conversations (absent : celui des
 * conversations), modèle des pages et des fonctions (`ai.oneShot`, `ai.startAgent` ; absent : celui de l’agent),
 * éditeur de texte qui ouvre le dossier de travail.
 */
export interface AgentPreferences {
  shownModels: ShownModels;
  titling: ModelChoice | null;
  pageModel: ModelChoice | null;
  textEditor: { command: string } | null;
  /** Péremption des sessions du fil d’un agent, en heures (AP-15) ; absente : 6 h. */
  sessionHours?: number | null;
}

const PREFERENCE_KEYS: Record<keyof AgentPreferences, string> = {
  shownModels: "agents.shownModels",
  titling: "agents.titling",
  pageModel: "agents.pageModel",
  textEditor: "agents.textEditor",
  sessionHours: "agents.sessionHours",
};

const EMPTY_PREFERENCES: AgentPreferences = {
  shownModels: {},
  titling: null,
  pageModel: null,
  textEditor: null,
  sessionHours: null,
};

interface PreferencesState {
  values: AgentPreferences;
  status: "idle" | "loading" | "ready" | "error";
  error?: string;
  load: () => Promise<void>;
  /** Enregistre aussitôt ; un échec remet la valeur précédente et remonte l’erreur. */
  save: <Key extends keyof AgentPreferences>(key: Key, value: AgentPreferences[Key]) => Promise<void>;
}

export const useAgentPreferences = create<PreferencesState>((set, get) => ({
  values: EMPTY_PREFERENCES,
  status: "idle",
  async load() {
    set({ status: "loading", error: undefined });
    try {
      const keys = Object.keys(PREFERENCE_KEYS) as Array<keyof AgentPreferences>;
      // Toutes les préférences du panneau en un appel.
      const read = await invoke<Record<string, unknown>>("settings.getMany", {
        keys: keys.map((key) => PREFERENCE_KEYS[key]),
      });
      const values = { ...EMPTY_PREFERENCES };
      for (const key of keys) {
        const value = read[PREFERENCE_KEYS[key]];
        if (value !== null && value !== undefined) Object.assign(values, { [key]: value });
      }
      set({ values, status: "ready" });
    } catch (error) {
      set({ status: "error", error: errorMessage(error) });
    }
  },
  async save(key, value) {
    const previous = get().values;
    set({ values: { ...previous, [key]: value } });
    try {
      await invoke("settings.set", { key: PREFERENCE_KEYS[key], value });
    } catch (error) {
      set({ values: { ...get().values, [key]: previous[key] } });
      throw error;
    }
  },
}));

/** Préférences des agents, chargées à la première lecture. */
export function usePreferences(): AgentPreferences {
  const values = useAgentPreferences((state) => state.values);
  const status = useAgentPreferences((state) => state.status);
  useEffect(() => {
    // L’état courant, pas celui du rendu : deux composants montés ensemble ne lisent qu’une fois.
    const state = useAgentPreferences.getState();
    if (status === "idle" && state.status === "idle") void state.load();
  }, [status]);
  return values;
}

/**
 * Modèles affichés d’un harnais ; un modèle déjà choisi reste proposé même masqué, comme dans OneApp. Si aucun des
 * modèles affichés n’existe plus dans le catalogue (identifiants changés par une nouvelle version du harnais), le
 * réglage est périmé : tous les modèles restent proposés, au lieu d’une liste vide. Une liste de modèles affichés vide
 * reste un choix de l’utilisateur.
 */
export function shownModelsOf(
  models: readonly HarnessModel[],
  shown: readonly string[] | undefined,
  selected?: string,
): HarnessModel[] {
  // Une liste vide est un choix (« Modèle par défaut » seul) ; une liste dont aucun modèle n’existe plus est périmée.
  if (!shown || (shown.length > 0 && !models.some((model) => shown.includes(model.id))))
    return models.filter((model) => !model.older || model.id === selected);
  return models.filter((model) => shown.includes(model.id) || model.id === selected);
}

/**
 * Modèles d’un harnais, relus quand le harnais ou le dossier change, avec l’erreur de lecture s’il y en a une : une
 * liste vide sans raison laissait l’utilisateur sans piste (harnais absent, serveur qui ne répond pas…). Pendant la
 * lecture et après un échec, les modèles déjà connus restent proposés.
 */
export function useHarnessCatalog(provider: Provider, cwd: string, enabled = true) {
  const [catalog, setCatalog] = useState<{ models: HarnessModel[]; loading?: boolean; error?: string }>({
    models: knownModels(provider),
    loading: enabled,
  });
  useEffect(() => {
    let active = true;
    setCatalog({ models: knownModels(provider), loading: enabled });
    if (!enabled) return;
    listModels(provider, cwd).then(
      (models) => active && setCatalog({ models }),
      (failure: unknown) =>
        active &&
        setCatalog({
          models: knownModels(provider),
          error: messages().agent.choice.listUnavailable(errorMessage(failure)),
        }),
    );
    return () => {
      active = false;
    };
  }, [provider, cwd, enabled]);
  return catalog;
}

/**
 * Nom du modèle que le harnais a déclaré avoir lancé pour ce choix (« Opus 5.5 ») ; `undefined` s’il n’a encore rien
 * lancé, ou si le choix a changé depuis. Un modèle hors de la liste garde son identifiant.
 */
export function launchedName(
  choice: ModelChoice,
  models: readonly HarnessModel[],
  launched: LaunchedModel | undefined,
): string | undefined {
  if (!launched || launched.provider !== choice.provider || launched.asked !== choice.model) return undefined;
  return models.find(({ id }) => id === launched.model)?.name ?? launched.model;
}

/** Nom d’un choix qui a un modèle : la version lancée si elle est connue, sinon celle que donne la liste. */
export function modelNameOf(
  choice: ModelChoice,
  models: readonly HarnessModel[],
  launched?: LaunchedModel,
): string | undefined {
  if (!choice.model) return undefined;
  return launchedName(choice, models, launched) ?? models.find(({ id }) => id === choice.model)?.name ?? choice.model;
}

/** Nom d’un modèle dans un menu : un alias dit qu’il suit la dernière version (« Opus 5.6 (dernière version) »). */
export function modelOptionLabel(model: HarnessModel): string {
  return model.alias && model.id !== "default" ? messages().agent.choice.latestVersion(model.name) : model.name;
}

/**
 * Libellé court du modèle d’une conversation, comme « gpt-6.1 · élevé » dans OneApp : la version lancée, jamais celle
 * que la liste donne aujourd’hui à un alias (une réponse passée a pu venir d’une autre).
 */
export function modelChoiceLabel(
  choice: ModelChoice,
  models: readonly HarnessModel[],
  launched?: LaunchedModel,
): string {
  const ran = launchedName(choice, models, launched);
  const listed = models.find(({ id }) => id === choice.model);
  const model = choice.model ? (ran ?? (listed ? aliasName(listed) : choice.model)) : undefined;
  const effort = choice.effort ? effortLabel(choice.effort).toLocaleLowerCase(intlLocale()) : undefined;
  return [model ?? `${PROVIDER_LABEL[choice.provider]} · ${ran ?? messages().agent.defaultModel}`, effort]
    .filter(Boolean)
    .join(" · ");
}
