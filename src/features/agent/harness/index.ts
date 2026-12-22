import { createSession as createNativeSession, listNativeModels, unreadModels } from "./native";
import type { HarnessModel, HarnessSession, LaunchedModel, Provider, SessionOptions } from "./types";

export {
  ALL_PROVIDERS,
  checkHarnesses,
  usableProvider,
  useHarnesses,
  useInstalledProviders,
} from "./installed";
export { aliasName, probe } from "./native";
export * from "./types";

/** Ouvre une conversation dans le harnais demandé ; Rust parle son protocole. */
export function createSession(options: SessionOptions): Promise<HarnessSession> {
  return createNativeSession(options);
}

const catalogs = new Map<Provider, Promise<HarnessModel[]>>();
const read = new Map<Provider, HarnessModel[]>();

/** Modèles proposés par un harnais ; lu une fois par lancement d’Alfred. */
export function listModels(provider: Provider, cwd: string): Promise<HarnessModel[]> {
  let catalog = catalogs.get(provider);
  if (!catalog) {
    catalog = listNativeModels(provider, cwd);
    catalogs.set(provider, catalog);
    // Un échec (CLI absent, non connecté) ne doit pas rester en cache.
    catalog.then(
      (models) => read.set(provider, models),
      () => catalogs.delete(provider),
    );
  }
  return catalog;
}

/** Derniers modèles lus d’un harnais, sans attendre ; avant la première lecture, les alias de Claude Code. */
export function knownModels(provider: Provider): HarnessModel[] {
  return read.get(provider) ?? unreadModels(provider);
}

/**
 * Le harnais a lancé une autre version que celle annoncée par la liste lue (CLI mis à jour pendant qu’Alfred tourne) :
 * la liste se relit à la prochaine ouverture d’un sélecteur.
 */
export function noteLaunched({ provider, asked, model }: LaunchedModel): void {
  const listed = read.get(provider)?.find(({ id }) => id === (asked ?? "default"));
  if (listed?.resolved && listed.resolved !== model) catalogs.delete(provider);
}
