/**
 * Modèle réglé pour un module : le harnais, le modèle et l’effort de ses pages agent et de ses appels au modèle
 * (`ai.oneShot`, `ai.startAgent`), en place de « Pages et fonctions » (Réglages → Agent). Préférence
 * `agents.module.<module>`. Un module secret n’a que des modèles secrets (`ai_secret.rs`) : la règle passe par
 * `ModuleRule`, et le cœur la vérifie de nouveau à l’ouverture de chaque session.
 */
import { useEffect, useMemo } from "react";
import { create } from "zustand";
import { invoke } from "../../lib/native";
import { harnessSecret, moduleSecret, type SecretListing, secrets, useSecrets } from "../aiModels/secret";
import type { ModuleRule } from "./pageModel";
import type { ModelChoice } from "./panel/agentPreferences";

export const moduleModelKey = (module: string) => `agents.module.${module}`;

interface ModuleModelsState {
  /** Choix lus, par module ; `null` : « Comme les pages ». */
  values: Record<string, ModelChoice | null>;
  /** Lecture en échec, par module : dite à l’écran, jamais prise pour « Comme les pages ». */
  errors: Record<string, string>;
  load: (module: string) => Promise<ModelChoice | null>;
  /** Lit en fond si besoin ; un échec reste dans `errors`. */
  refresh: (module: string) => void;
  /** Enregistre aussitôt ; un échec remet la valeur précédente et remonte l’erreur. */
  save: (module: string, value: ModelChoice | null) => Promise<void>;
}

const reading = new Map<string, Promise<ModelChoice | null>>();

export const useModuleModels = create<ModuleModelsState>((set, get) => ({
  values: {},
  errors: {},
  refresh(module) {
    get()
      .load(module)
      .then(
        () => undefined,
        (error: unknown) =>
          set({ errors: { ...get().errors, [module]: error instanceof Error ? error.message : String(error) } }),
      );
  },
  load(module) {
    if (module in get().values) return Promise.resolve(get().values[module] ?? null);
    let pending = reading.get(module);
    if (!pending) {
      const key = moduleModelKey(module);
      pending = invoke<Record<string, unknown>>("settings.getMany", { keys: [key] })
        .then((read) => {
          const value = (read?.[key] as ModelChoice | null | undefined) ?? null;
          const { [module]: _failed, ...errors } = get().errors;
          set({ values: { ...get().values, [module]: value }, errors });
          return value;
        })
        .finally(() => reading.delete(module));
      reading.set(module, pending);
    }
    return pending;
  },
  async save(module, value) {
    const previous = get().values[module] ?? null;
    set({ values: { ...get().values, [module]: value } });
    try {
      await invoke("settings.set", { key: moduleModelKey(module), value });
    } catch (error) {
      set({ values: { ...get().values, [module]: previous } });
      throw error;
    }
  },
}));

/** Le module d’une référence (« module/page », « module/page@copie »). */
export function moduleOf(reference: string): string {
  return reference.split("/")[0] ?? reference;
}

/** Ce que le module impose : son modèle réglé et, s’il est secret, le filtre des modèles secrets. */
export async function moduleRule(module: string): Promise<ModuleRule & { secret: boolean }> {
  const [choice, listing] = await Promise.all([useModuleModels.getState().load(module), secrets()]);
  return ruleOf(choice, listing, module);
}

function ruleOf(choice: ModelChoice | null | undefined, listing: SecretListing | undefined, module: string) {
  const secret = moduleSecret(listing, module);
  return {
    choice,
    secret,
    ...(secret && listing
      ? { allow: (model: ModelChoice) => harnessSecret(listing.models, model.provider, model.model) }
      : {}),
  };
}

/**
 * La règle du module pour un écran : ce qui est déjà lu s’affiche tout de suite, le reste se lit en fond. Tant que la
 * liste des modèles secrets n’est pas lue, rien n’est filtré ; le cœur refuse de toute façon un modèle public.
 */
export function useModuleRule(module: string): ModuleRule & { secret: boolean } {
  const choice = useModuleModels((state) => state.values[module]);
  const listing = useSecrets((state) => state.listing);
  useEffect(() => {
    useModuleModels.getState().refresh(module);
    if (!useSecrets.getState().listing) useSecrets.getState().refresh();
  }, [module]);
  return useMemo(() => ruleOf(choice, listing, module), [choice, listing, module]);
}
