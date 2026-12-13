/**
 * Modèles secrets (`src-tauri/src/ai_secret.rs`) : les modèles estampillés secrets par l’utilisateur (harnais et
 * modèle, API et modèle), et les modules dont les données ne passent que par eux. Le cœur fait respecter la règle ;
 * l’interface s’en sert pour ne proposer que des modèles secrets à un module secret, et pour le dire.
 */
import { create } from "zustand";
import { AlfredError, invoke, onNativeEvent } from "../../lib/native";
import type { Provider } from "../agent/harness/types";

/** Tous les modèles d’un hôte ou d’un harnais. */
export const ANY_MODEL = "*";

export interface SecretModels {
  remote: { host: string; model: string }[];
  harness: { provider: Provider; model: string }[];
}

export interface SecretModule {
  module: string;
  name: string;
  /** Le module se déclare secret dans son `module.json` : l’utilisateur ne peut pas le retirer. */
  declared: boolean;
  secret: boolean;
}

export interface SecretListing {
  models: SecretModels;
  modules: SecretModule[];
  /** Le service IA d’Alfred, et s’il se déclare secret au déploiement. */
  service: { name: string; secret: boolean } | null;
}

export const readSecrets = () => invoke<SecretListing>("ai.secret.list");

export const setSecretModel = (
  args:
    | { kind: "harness"; provider: Provider; model?: string; secret: boolean }
    | { kind: "remote"; baseUrl?: string; host?: string; model?: string; secret: boolean },
) => invoke<SecretListing>("ai.secret.setModel", args);

export const setModuleSecret = (module: string, secret: boolean) =>
  invoke<SecretListing>("ai.secret.setModule", { module, secret });

/** Même règle que le cœur : un harnais sans modèle (celui du CLI) n’est secret que si tout le harnais l’est. */
export function harnessSecret(models: SecretModels | undefined, provider: Provider, model?: string): boolean {
  const named = model?.trim() && model.trim() !== "default" ? model.trim() : undefined;
  return (models?.harness ?? []).some(
    (entry) =>
      entry.provider === provider && (entry.model === ANY_MODEL || (named !== undefined && entry.model === named)),
  );
}

export function moduleSecret(listing: SecretListing | undefined, module: string): boolean {
  return listing?.modules.some((entry) => entry.module === module && entry.secret) ?? false;
}

/** « tous les modèles » pour `*`. */
export function modelLabel(model: string): string {
  return model === ANY_MODEL ? "tous les modèles" : model;
}

interface SecretsState {
  listing?: SecretListing;
  error?: string;
  load: () => Promise<SecretListing>;
  /** Relit en fond : un échec reste dans `error`, la dernière liste connue reste affichée. */
  refresh: () => void;
  /** Remplace la liste par la réponse d’une commande (`setModel`, `setModule`). */
  apply: (listing: SecretListing) => void;
}

let loading: Promise<SecretListing> | undefined;

/** Liste partagée : une seule lecture à la fois ; un écran la relit quand le cœur annonce un changement. */
export const useSecrets = create<SecretsState>((set) => ({
  async load() {
    loading ??= readSecrets()
      .then((listing) => {
        set({ listing, error: undefined });
        return listing;
      })
      .catch((error: unknown) => {
        set({ error: error instanceof Error ? error.message : String(error) });
        throw error;
      })
      .finally(() => {
        loading = undefined;
      });
    return loading;
  },
  refresh() {
    useSecrets
      .getState()
      .load()
      .then(
        () => undefined,
        (error: unknown) => set({ error: error instanceof Error ? error.message : String(error) }),
      );
  },
  apply(listing) {
    set({ listing, error: undefined });
  },
}));

/** La liste à jour, pour un appel au modèle : un module a pu se déclarer secret depuis la dernière lecture. */
export function secrets(): Promise<SecretListing> {
  return useSecrets.getState().load();
}

/** Relit la liste quand le cœur annonce un changement (`ai:secret`) ; rend de quoi arrêter l’écoute. */
export function followSecrets(): () => void {
  return onNativeEvent("ai:secret", () => useSecrets.getState().refresh());
}

/** Erreur « module secret » : la même forme que celle du cœur (`detail.code = "ai-secret"`). */
export function secretRefused(module: string, what: string): AlfredError {
  return new AlfredError({
    message: `Le module « ${module} » est secret : ${what} Choisissez un modèle estampillé secret (Réglages → Modèles d’IA, ou les réglages du module).`,
    detail: { code: "ai-secret", module },
  });
}
