import { messages } from "../../i18n";
import type { MemoryModel, MemoryOverview, MemorySource } from "./core";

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
