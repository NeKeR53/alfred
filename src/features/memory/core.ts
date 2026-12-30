/**
 * Mémoire d’Alfred (`src-tauri/src/memory/`) : ce que fait l’utilisateur dans l’application, gardé dans un dossier de
 * fichiers Markdown. Activée d’office, partout ; l’utilisateur la coupe, ou choisit ses modules.
 */
import { messages } from "../../i18n";
import { invoke, onNativeEvent } from "../../lib/native";

/** Réglage d’une source : suit l’interrupteur global, toujours mémorisée, ou jamais. */
export type MemoryMode = "herite" | "toujours" | "jamais";

interface MemorySettings {
  enabled: boolean;
  paused: boolean;
  folder: string | null;
  modules: Record<string, MemoryMode>;
  /** Modules dont « Envoyer dans la mémoire » est activé. */
  files: string[];
  rawDays: number;
  /** L’utilisateur sait que la mémoire est activée. */
  announced: boolean;
}

/** Une source réglable : un module de l’espace, ou l’agent. */
interface MemorySource {
  id: string;
  name: string;
  mode: MemoryMode;
  /** Noté quand la mémoire marche ; faux, ce qui est déjà gardé reste. */
  noted: boolean;
  /** Ce que donne la règle de résolution en ce moment. */
  active: boolean;
  /** Données secrètes : rien de ce module ne s’envoie dans la mémoire. */
  secret?: boolean;
  /** Notes d’un agent, et pas d’un module. */
  agent?: boolean;
}

/** Ce que la mémoire garde, semaine par semaine sur un an, de la plus ancienne à celle d’aujourd’hui. */
export interface MemoryWeeks {
  notes: number[];
  /** Textes complets encore gardés. */
  raw: number[];
}

export interface MemoryOverview {
  settings: MemorySettings;
  /** L’interrupteur général tel qu’il agit. */
  general: boolean;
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
  /** `auto` (suit le modèle de langage), `capability`, `remote`… (`ai_providers::memory_model`). */
  mode: string;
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

export const readMemoryWeeks = () => invoke<MemoryWeeks>("memory.weeks");

export type MemoryPatch = Partial<Pick<MemorySettings, "enabled" | "paused" | "rawDays" | "announced">> & {
  general?: boolean;
  folder?: string | null;
  module?: string;
  mode?: MemoryMode;
  /** Avec `module` : noté ou pas à partir de maintenant. */
  noted?: boolean;
  /** Avec `module` : « Envoyer dans la mémoire ». */
  files?: boolean;
};

export const updateMemory = (patch: MemoryPatch) => invoke<MemoryOverview>("memory.update", patch);

/** L’utilisateur vient d’apprendre que la mémoire est activée. Un échec n’est pas à montrer : le cœur redemandera. */
export const markMemoryAnnounced = () =>
  void updateMemory({ announced: true }).catch((error) => console.warn("memory.update", error));

export const readMemoryModel = () => invoke<MemoryModel>("memory.model");

export const consolidateMemory = () => invoke<{ started: boolean }>("memory.consolidate");

export const forgetMemory = (target: { module?: string; day?: string; path?: string }) =>
  invoke<{ removed: number }>("memory.forget", target);

/** Le modèle de la consolidation en une phrase. */
export function describeMemoryModel(model: MemoryModel | undefined): string {
  if (!model) return "…";
  const t = messages().memory.describe;
  if (!model.ready) return t.noModel;
  // Comme avant la traduction : une valeur absente s’écrit telle quelle.
  const host = String(model.host);
  const effective = String(model.effectiveModel);
  if (model.via === "module") return t.ownApi(host, effective);
  if (model.via === "service" && model.service) return t.service(model.service, effective);
  return t.alfredModel(host, effective);
}

/** L’état de la mémoire en une phrase. */
export function describeMemory(overview: MemoryOverview): string {
  const { settings, sources, general } = overview;
  const t = messages().memory.describe;
  if (!general) return t.disabled;
  if (settings.paused) return t.paused;
  const names = (list: MemorySource[]) => list.map((source) => source.name).join(", ");
  const silent = sources.filter((source) => !source.noted);
  if (settings.enabled) return silent.length > 0 ? t.enabledExcept(names(silent)) : t.enabled;
  return t.enabledFor(names(sources.filter((source) => source.noted)));
}

export const core = {
  filesReveal: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("files.reveal", ...args),
  memoryFacts: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("memory.facts", ...args),
  memoryFactsForget: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("memory.facts.forget", ...args),
  memoryFactsRestore: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("memory.facts.restore", ...args),
};

export const coreEvents = {
  aiProviders: (handler: (payload: unknown) => void) => onNativeEvent("ai:providers", handler),
  memoryAnnounce: (handler: (payload: unknown) => void) => onNativeEvent("memory:announce", handler),
};

/** Nom choisi par l’appelant (événement qui dépend d’une donnée). */
export { onNativeEvent as onCoreEvent } from "../../lib/native";
