/**
 * Mémoire d’Alfred (`src-tauri/src/memory/`) : ce que fait l’utilisateur dans l’application, gardé dans un dossier de
 * fichiers Markdown, à la demande. Désactivée par défaut ; activée partout, par module, ou partout sauf certains.
 */
import { invoke } from "../../lib/native";
import type { AiMode } from "../space/AiProvidersSection";

/** Réglage d’une source : suit l’interrupteur global, toujours mémorisée, ou jamais. */
export type MemoryMode = "herite" | "toujours" | "jamais";

export interface MemorySettings {
  enabled: boolean;
  paused: boolean;
  folder: string | null;
  modules: Record<string, MemoryMode>;
  rawDays: number;
}

/** Une source réglable : un module de l’espace, ou l’agent. */
export interface MemorySource {
  id: string;
  name: string;
  mode: MemoryMode;
  /** Ce que donne la règle de résolution en ce moment. */
  active: boolean;
}

export interface MemoryOverview {
  settings: MemorySettings;
  folder: string;
  defaultFolder: string;
  folderExists: boolean;
  sources: MemorySource[];
  status: {
    indexing: boolean;
    consolidating: boolean;
    files: number;
    indexedAt: string | null;
    consolidatedAt: string | null;
    error: string | null;
    semanticError: string | null;
    writerError: string | null;
  };
}

/** Le modèle de la consolidation, séparé de celui du chat. Jamais la clé. */
export interface MemoryModel {
  mode: AiMode;
  baseUrl: string;
  model: string;
  hasKey: boolean;
  /** Ce qui décide : `module` (choix propre à la mémoire), `global`, `service` (service IA d’Alfred), `none`. */
  via: string;
  ready: boolean;
  host: string | null;
  effectiveModel: string | null;
  service: string | null;
}

/** Identifiant réservé du réglage de la consolidation (`ai_providers::MEMORY_SCOPE`). */
export const MEMORY_SCOPE = "_memoire";

export const MEMORY_CHANGED = "memory:changed";

export const readMemory = () => invoke<MemoryOverview>("memory.overview");

export type MemoryPatch = Partial<Pick<MemorySettings, "enabled" | "paused" | "rawDays">> & {
  folder?: string | null;
  module?: string;
  mode?: MemoryMode;
};

export const updateMemory = (patch: MemoryPatch) => invoke<MemoryOverview>("memory.update", patch);

export const readMemoryModel = () => invoke<MemoryModel>("memory.model");

export const saveMemoryModel = (args: Record<string, unknown>) => invoke<MemoryModel>("memory.setModel", args);

export const consolidateMemory = () => invoke<{ started: boolean }>("memory.consolidate");

export const forgetMemory = (target: { module?: string; day?: string; path?: string }) =>
  invoke<{ removed: number }>("memory.forget", target);

/** Le modèle de la consolidation en une phrase. */
export function describeMemoryModel(model: MemoryModel | undefined): string {
  if (!model) return "…";
  if (!model.ready)
    return "Aucun modèle de langage : les synthèses se font sans rédaction (listes des événements, décisions et actions).";
  if (model.via === "module") return `Mon service : ${model.host}, modèle ${model.effectiveModel}.`;
  if (model.via === "service" && model.service) return `${model.service}, modèle ${model.effectiveModel}.`;
  return `Le modèle de langage d’Alfred : ${model.host}, modèle ${model.effectiveModel}.`;
}

/** L’état de la mémoire en une phrase. */
export function describeMemory(overview: MemoryOverview): string {
  const { settings, sources } = overview;
  if (settings.paused) return "En pause : rien n’est noté.";
  const active = sources.filter((source) => source.active);
  const excluded = sources.filter((source) => source.mode === "jamais");
  if (settings.enabled)
    return excluded.length > 0
      ? `Activée partout, sauf ${excluded.map((source) => source.name).join(", ")}.`
      : "Activée partout.";
  if (active.length > 0) return `Activée pour ${active.map((source) => source.name).join(", ")}.`;
  return "Désactivée : rien n’est noté.";
}
