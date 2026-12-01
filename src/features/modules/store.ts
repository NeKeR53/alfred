/**
 * Couche de données des modules : le seul endroit qui appelle `invoke` pour les modules et qui écoute leurs
 * événements (D 2.6 de docs/refonte-reglages.md).
 *
 * - L’état de chaque module vient du cœur (`modules.overview`) : plus de calcul à trois sources dans l’interface.
 * - Les événements du cœur sont regroupés (250 ms) : une rafale ne relit qu’une fois.
 * - Une action ne relit rien : elle attend l’événement que le cœur émet après elle.
 * - Une seule vérification réseau des marketplaces : à l’ouverture d’Alfred, toutes les 30 minutes, et au bouton.
 * - Un partage en équipe qui passe en échec produit une notification.
 */
import { create } from "zustand";
import { invoke, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { type ClientsOverview, deleteClient, deleteInstance, listClients, testClient } from "../clients/api";
import { deleteVaultEntry, listVault, type VaultEntry } from "../vault/api";
import {
  type CatalogModule,
  errorMessage,
  type Marketplace,
  type ModulePublication,
  type ModuleUpdate,
  marketplaceApi,
} from "./api";

export type StatusTone = "success" | "warning" | "danger" | "info" | "neutral";

/** État d’un module, calculé par le cœur (`modules.overview`). */
export interface ModuleOverview {
  module: string;
  name: string;
  version: string;
  description: string;
  readOnly: boolean;
  hidden: boolean;
  origin: { kind: "marketplace" | "local" | "detached"; name: string | null; pinned: boolean; edited: boolean };
  /** Étapes obligatoires du parcours de configuration qui restent, sur leur total. */
  setup: { ready: boolean; left: number; total: number };
  update: {
    available: string | null;
    blocked: string | null;
    pinned: boolean;
    sourceMissing: boolean;
    withdrawn: boolean;
    locallyModified: boolean;
    edited: boolean;
  } | null;
  publications: Array<{ marketplaceName: string; version: string; modified: boolean }>;
  /** Partage en équipe, pour un module qui déclare des tables à partager. */
  share: {
    linked: boolean;
    url: string | null;
    lastSync: string | null;
    lastError: string | null;
    problems: string[];
  } | null;
  /** Le seul état montré dans la liste : le plus important. */
  status: { label: string; tone: StatusTone };
}

/** Un module d’un marketplace, avec le marketplace qui le propose. */
export interface CatalogEntry {
  key: string;
  marketplace: Marketplace;
  module: CatalogModule;
}

/** Dossier du poste accordé à un module. */
export interface GrantedFolder {
  id: string;
  path: string;
  label: string;
  grantedAt: string;
  grantedBy: "user" | "agent";
}

/** Environnement Python d’un module. */
export interface PythonEnv {
  module: string;
  status: "ready" | "pending" | "installing" | "failed" | "uv-missing" | "invalid";
  version: string | null;
  python: string | null;
  message: string | null;
}

/** Comptes des services et entrées du coffre, réunis dans l’onglet Comptes et clés. */
export interface Accounts {
  clients: ClientsOverview;
  vault: VaultEntry[];
}

/** Événements du cœur qui changent l’état des modules. */
const EVENTS = [
  "space:changed",
  "space:switched",
  "clients:changed",
  "vault:changed",
  "teamSync:changed",
  "folders:changed",
  "folders:granted",
  "folders:revoked",
];
export const BATCH_MS = 250;
export const CHECK_INTERVAL_MS = 30 * 60 * 1000;

interface ModulesState {
  /** `undefined` avant la première lecture. */
  overview: ModuleOverview[] | undefined;
  updates: ModuleUpdate[];
  publications: ModulePublication[];
  marketplaces: Marketplace[] | undefined;
  /** `undefined` tant que le catalogue n’a pas été demandé. */
  catalog: CatalogEntry[] | undefined;
  accounts: Accounts | undefined;
  python: PythonEnv[];
  /** Dossiers accordés, par module, pour les fiches ouvertes. */
  folders: Record<string, GrantedFolder[]>;
  /** Lecture en cours, avec des données déjà là. */
  loading: boolean;
  /** Dernier échec de lecture, ou `undefined`. */
  error: string | undefined;
  /** Date de la dernière lecture réussie. */
  updatedAt: number | undefined;
  /** Vérification réseau des marketplaces en cours. */
  checking: boolean;
  /** Relit ce que le cœur sait déjà, sans réseau. */
  reload: () => Promise<void>;
  /** Interroge les marketplaces distants, puis relit. */
  check: () => Promise<void>;
  /** Lit les modules de chaque marketplace branché. */
  loadCatalog: () => Promise<void>;
  /** Lit les dossiers accordés à un module (fiche ouverte) ; relus ensuite avec le reste. */
  loadFolders: (module: string) => Promise<void>;
  addMarketplace: (url: string) => Promise<Marketplace>;
  removeMarketplace: (id: string) => Promise<void>;
}

/**
 * Actions sur les modules et les comptes. Aucune ne relit : le cœur émet un événement après chacune
 * (`space:changed`, `teamSync:changed`, `folders:revoked`, `clients:changed`, `vault:changed`), et la relecture
 * groupée suit. Seule exception : `shareUnlink`, que le cœur n’annonce pas.
 */
export const moduleActions = {
  pin: (module: string, pinned: boolean) => marketplaceApi.pin(module, pinned),
  detach: (module: string) => marketplaceApi.detach(module),
  allowEdits: (module: string) => marketplaceApi.allowEdits(module),
  uninstall: (module: string, deleteData: boolean) => marketplaceApi.uninstall(module, deleteData),
  update: (module: string, replaceChanges: boolean, version?: string) =>
    marketplaceApi.update(module, { replaceChanges, version }),
  install: (marketplace: string, module: string, version?: string) =>
    marketplaceApi.install(marketplace, module, version),
  shareLink: (module: string, url: string) => invoke("teamSync.link", { module, url }),
  shareRun: (module: string) => invoke("teamSync.run", { module }),
  async shareUnlink(module: string) {
    await invoke("teamSync.unlink", { module });
    await useModules.getState().reload();
  },
  revokeFolder: (module: string, folder: string) => invoke("folders.revoke", { module, folder }),
  testAccount: (client: string, instance?: string) => testClient(client, instance),
  deleteAccount: (client: string, instance?: string) =>
    instance ? deleteInstance(client, instance) : deleteClient(client),
  deleteVault: (id: string) => deleteVaultEntry(id),
};

let generation = 0;
let catalogWanted = false;

async function readCatalog(marketplaces: Marketplace[]): Promise<CatalogEntry[]> {
  const lists = await Promise.all(
    marketplaces.map(async (marketplace) => {
      const modules = await marketplaceApi.modules(marketplace.id).catch(() => [] as CatalogModule[]);
      return modules.map((module) => ({ key: `${marketplace.id}/${module.id}`, marketplace, module }));
    }),
  );
  return lists.flat();
}

const readFolders = (module: string) =>
  invoke<GrantedFolder[]>("folders.list", { module }).catch(() => [] as GrantedFolder[]);

/** Partages passés en échec depuis la lecture précédente. */
export function newShareFailures(before: ModuleOverview[] | undefined, after: ModuleOverview[]): ModuleOverview[] {
  if (!before) return [];
  return after.filter((module) => {
    const error = module.share?.lastError;
    if (!error) return false;
    const previous = before.find((candidate) => candidate.module === module.module);
    return !previous?.share?.lastError;
  });
}

export const useModules = create<ModulesState>((set, get) => ({
  overview: undefined,
  updates: [],
  publications: [],
  marketplaces: undefined,
  catalog: undefined,
  accounts: undefined,
  python: [],
  folders: {},
  loading: false,
  error: undefined,
  updatedAt: undefined,
  checking: false,

  async reload() {
    const request = ++generation;
    set({ loading: true });
    try {
      const known = Object.keys(get().folders);
      const [overview, updates, publications, marketplaces, clients, vault, python, folders] = await Promise.all([
        invoke<{ modules: ModuleOverview[] }>("modules.overview"),
        marketplaceApi.updates(false),
        marketplaceApi.publications().catch(() => [] as ModulePublication[]),
        marketplaceApi.list(),
        listClients(),
        listVault(),
        invoke<{ envs: PythonEnv[] }>("python.envs")
          .then((result) => result.envs)
          .catch(() => [] as PythonEnv[]),
        Promise.all(known.map((module) => readFolders(module))),
      ]);
      const catalog = catalogWanted ? await readCatalog(marketplaces) : get().catalog;
      // Une réponse dépassée par une lecture plus récente ne l’écrase pas.
      if (request !== generation) return;
      const before = get().overview;
      set({
        overview: overview.modules,
        updates,
        publications,
        marketplaces,
        catalog,
        accounts: { clients, vault },
        python,
        folders: Object.fromEntries(known.map((module, index) => [module, folders[index] ?? []])),
        loading: false,
        error: undefined,
        updatedAt: Date.now(),
      });
      for (const failed of newShareFailures(before, overview.modules)) {
        notify({
          title: `Partage de ${failed.name} en échec`,
          description: failed.share?.lastError ?? undefined,
          tone: "error",
          source: "Modules",
          action: { label: "Ouvrir la fiche", run: () => openModulesHook.current?.(failed.module) },
        });
      }
    } catch (failure) {
      if (request === generation) set({ loading: false, error: errorMessage(failure) });
    }
  },

  async check() {
    if (get().checking) return;
    set({ checking: true });
    try {
      // Un marketplace injoignable garde son erreur dans la liste ; les autres sont vérifiés quand même.
      await marketplaceApi.updates(true);
    } catch (failure) {
      notify({ title: "Vérification des mises à jour impossible", description: errorMessage(failure), tone: "error" });
    } finally {
      set({ checking: false });
    }
    // La vérification réseau n’émet aucun événement : la relecture est la sienne, pas un doublon.
    await get().reload();
  },

  async loadCatalog() {
    catalogWanted = true;
    const marketplaces = get().marketplaces ?? (await marketplaceApi.list());
    const catalog = await readCatalog(marketplaces);
    set({ marketplaces, catalog });
  },

  async loadFolders(module) {
    const folders = await readFolders(module);
    set((state) => ({ folders: { ...state.folders, [module]: folders } }));
  },

  async addMarketplace(url) {
    const added = await marketplaceApi.add(url);
    // Ajouter un marketplace n’émet aucun événement : sa lecture est la seule.
    await get().reload();
    if (!catalogWanted) await get().loadCatalog();
    return added;
  },

  async removeMarketplace(id) {
    await marketplaceApi.remove(id);
    await get().reload();
  },
}));

/** Ouverture d’une fiche depuis une notification ; fournie par la page Modules (évite une dépendance circulaire). */
export const openModulesHook: { current: ((module: string) => void) | undefined } = { current: undefined };

/** Mises à jour que l’utilisateur peut appliquer : disponibles, hors modules figés et bloqués. */
export function countPendingUpdates(updates: ModuleUpdate[]): number {
  return updates.filter((update) => update.available !== null && !update.pinned && !update.blocked).length;
}

let users = 0;
let stop: (() => void) | undefined;

/**
 * Démarre la couche de données (une seule fois, quel que soit le nombre d’utilisateurs) : première lecture, écoute
 * groupée des événements, vérification réseau à l’ouverture puis toutes les 30 minutes. Rend de quoi l’arrêter.
 */
export function startModules(): () => void {
  users += 1;
  if (users === 1) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const schedule = () => {
      clearTimeout(timer);
      timer = setTimeout(() => void useModules.getState().reload(), BATCH_MS);
    };
    const stops = EVENTS.map((name) => onNativeEvent(name, schedule));
    void useModules.getState().check();
    const interval = setInterval(() => void useModules.getState().check(), CHECK_INTERVAL_MS);
    stop = () => {
      clearTimeout(timer);
      clearInterval(interval);
      for (const unlisten of stops) unlisten();
    };
  }
  return () => {
    users -= 1;
    if (users === 0) {
      stop?.();
      stop = undefined;
    }
  };
}

/** Remet la couche à zéro (tests). */
export function resetModules() {
  stop?.();
  stop = undefined;
  users = 0;
  generation = 0;
  catalogWanted = false;
  useModules.setState({
    overview: undefined,
    updates: [],
    publications: [],
    marketplaces: undefined,
    catalog: undefined,
    accounts: undefined,
    python: [],
    folders: {},
    loading: false,
    error: undefined,
    updatedAt: undefined,
    checking: false,
  });
}
