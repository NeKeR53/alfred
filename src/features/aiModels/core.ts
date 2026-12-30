/**
 * Modèles d’IA d’Alfred, par fonctionnalité : où chacune tourne (cet ordinateur ou une API), le réglage par défaut,
 * les modèles locaux et ce que chaque module utilise. Le cœur : `src-tauri/src/ai/ai_providers.rs` et `ai_local.rs`
 * (voir `docs/capacites-ia.md`). Une clé n’est jamais renvoyée : seulement `hasKey`.
 */

import { invoke, onNativeEvent } from "../../lib/native";
import type { AiSetupStep } from "../setup/api";

/** Choix d’une fonctionnalité : `default` (suit le réglage par défaut), `local`, `remote` (son API), `managed`. */
type AiMode = "default" | "local" | "remote" | "managed";

export interface FeatureStatus {
  capability: string;
  label: string;
  mode: AiMode;
  /** Son API, gardée même quand elle n’est pas choisie. */
  baseUrl: string;
  model: string;
  voice: string;
  /** Le modèle demandé au fournisseur par défaut, quand la fonctionnalité le suit en API. */
  defaultModel: string;
  hasKey: boolean;
  effective: "local" | "remote" | "managed";
  /** Ce qui décide : son propre choix, le réglage par défaut, le service d’Alfred ; `none` : rien. */
  via: "capability" | "default" | "service" | "none";
  /** Faux : l’API choisie n’est pas complète (modèle ou adresse manquant) ; cet ordinateur sert en attendant. */
  complete: boolean;
  effectiveHost: string | null;
  effectiveModel: string | null;
  service: { name: string; model: string; ready: boolean } | null;
  local: { available: boolean; ready: boolean };
}

export interface DefaultStatus {
  /** `auto` : le service IA d’Alfred s’il existe, sinon cet ordinateur. */
  mode: "auto" | "local" | "remote" | "managed";
  effective: "local" | "remote" | "managed";
  baseUrl: string;
  host: string | null;
  hasKey: boolean;
}

export interface AiProviders {
  providers: FeatureStatus[];
  /** Le service IA fourni avec Alfred au déploiement, s’il y en a un. */
  service: { name: string; host: string } | null;
  default: DefaultStatus;
}

export interface LocalOption {
  id: string;
  label: string;
  bytes: number;
  installed: boolean;
  recommended: boolean;
  summary: string;
  nonCommercial?: boolean;
}

/** Les modèles locaux d’une fonctionnalité, sous une seule forme (`ai.localModels`). */
export interface LocalModels {
  capability: string;
  /** Le moteur local existe sur ce système. */
  available: boolean;
  options: LocalOption[];
  /** Le modèle qui sert. */
  current: string | null;
  /** Choisi, mais pas encore téléchargé. */
  wanted: string | null;
  downloading: { model: string; received: number; total: number } | null;
  error: { model: string; message: string } | null;
  damaged: string | null;
  /** Recherche par le sens : un modèle plus ancien qui sert en attendant. */
  serving: string | null;
  /** Les modèles téléchargés se suppriment un par un (dictée, images). */
  removable: boolean;
  /** Modèles d’avant, encore sur le disque et sans usage : à libérer, jamais à choisir. */
  former?: LocalOption[];
  kokoro?: { python: string | null; model: string | null; voices: string | null };
  readError?: string;
}

export interface ModuleProviders {
  modules: { module: string; name: string; steps: AiSetupStep[]; warnings: string[] }[];
}

export interface TestResult {
  ok: boolean;
  message: string;
}

export interface ModelList {
  ok: boolean;
  models: string[];
  /** Vrai : seuls les modèles de la fonctionnalité (reconnus à leur nom) sont gardés. */
  filtered?: boolean;
  /** `unlisted` : le service ne donne pas de liste, le nom se saisit ; `failed` : adresse, clé ou réseau à corriger. */
  reason?: "unlisted" | "failed";
  message?: string;
}

/** Ce qui annonce un changement d’un modèle ou d’un réglage. L’avancement d’un téléchargement vient de `ai:local`. */
export const AI_EVENTS = [
  "ai:providers",
  "ai:secret",
  "semantic:changed",
  "ocr:changed",
  "decisions:changed",
  "vision:changed",
  "voice:whisper",
  "voice:qwen",
];

export const readProviders = () => invoke<AiProviders>("ai.providers");
export const readLocalModels = () =>
  invoke<{ models: LocalModels[] }>("ai.localModels").then((result) => result.models);
export const readModuleProviders = () => invoke<ModuleProviders>("ai.moduleProviders").then((result) => result.modules);
export const setProvider = (args: Record<string, unknown>) => invoke<FeatureStatus>("ai.setProvider", args);
export const setModuleProvider = (args: Record<string, unknown>) =>
  invoke<{ steps: AiSetupStep[] }>("ai.setModuleProvider", args);
export const testProvider = (args: Record<string, unknown>) => invoke<TestResult>("ai.testProvider", args);
export const listModels = (args: Record<string, unknown>) => invoke<ModelList>("ai.listModels", args);
export const chooseLocalModel = (capability: string, model: string, path?: string) =>
  invoke<LocalModels>("ai.useLocalModel", { capability, model, ...(path ? { path } : {}) });
export const downloadLocalModel = (capability: string, model: string) =>
  invoke<LocalModels>("ai.downloadLocalModel", { capability, model });
export const removeLocalModel = (capability: string, model: string) =>
  invoke<LocalModels>("ai.removeLocalModel", { capability, model });

/** Modèle des décisions apprises (Laya 0.5), qui choisit l’agent d’une demande de la pastille : `learned/model.rs`. */
export interface LearnedModel {
  model: string;
  sizeMb: number;
  status: "missing" | "downloading" | "ready" | "damaged";
  received: number | null;
  total: number | null;
  error: string | null;
  damaged: string | null;
}

export const readLearnedModel = () => invoke<LearnedModel>("learned.model");
export const downloadLearnedModel = () => invoke<LearnedModel>("learned.download");

/** Hôte d’une adresse, pour les phrases. */
export function hostOf(address: string): string {
  try {
    return new URL(address).host;
  } catch {
    return address;
  }
}

/**
 * Fournisseurs d’API proposés, avec leur adresse compatible OpenAI (documentation de chacun, décembre 2026).
 * « Autre » : toute adresse compatible OpenAI (vLLM, Ollama, proxy de l’entreprise).
 */
export const PROVIDERS = [
  { id: "openai", label: "OpenAI", baseUrl: "https://api.openai.com/v1" },
  { id: "mistral", label: "Mistral", baseUrl: "https://api.mistral.ai/v1" },
  { id: "groq", label: "Groq", baseUrl: "https://api.groq.com/openai/v1" },
  { id: "openrouter", label: "OpenRouter", baseUrl: "https://openrouter.ai/api/v1" },
] as const;

/** Le fournisseur d’une adresse, d’après son hôte ; `other` sinon. */
export function providerOf(baseUrl: string): string {
  const host = hostOf(baseUrl);
  return PROVIDERS.find((provider) => hostOf(provider.baseUrl) === host)?.id ?? (baseUrl ? "other" : "openai");
}

/** Nom montré d’une adresse : le fournisseur connu, sinon son hôte. */
export function providerName(baseUrl: string): string {
  const id = providerOf(baseUrl);
  return PROVIDERS.find((provider) => provider.id === id)?.label ?? hostOf(baseUrl);
}

export const core = {
  aiSecretList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("ai.secret.list", ...args),
  aiSecretSetModel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("ai.secret.setModel", ...args),
  aiSecretSetModule: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("ai.secret.setModule", ...args),
};

export const coreEvents = {
  aiLocal: (handler: (payload: unknown) => void) => onNativeEvent("ai:local", handler),
  aiSecret: (handler: (payload: unknown) => void) => onNativeEvent("ai:secret", handler),
  learnedChanged: (handler: (payload: unknown) => void) => onNativeEvent("learned:changed", handler),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";
