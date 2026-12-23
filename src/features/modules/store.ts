/**
 * Couche de données des modules : le seul endroit qui appelle `invoke` pour les modules et qui écoute leurs
 * événements (D 2.6 de docs/refonte-reglages.md).
 *
 * - L’état de chaque module vient du cœur (`modules.overview`) : plus de calcul à trois sources dans l’interface.
 * - Les événements du cœur sont regroupés (250 ms) : une rafale ne relit qu’une fois.
 * - Une action ne relit rien : elle attend l’événement que le cœur émet après elle.
 * - Une seule vérification réseau des marketplaces : à l’ouverture d’Alfred, toutes les 30 minutes, et au bouton.
 *   Ce que le cœur sait déjà s’affiche sans l’attendre, et chaque lecture s’affiche dès son arrivée : une commande
 *   muette ou en échec ne retient que sa propre donnée, qui garde sa dernière valeur.
 * - Un partage en équipe qui passe en échec produit une notification.
 */
import { create } from "zustand";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { type ClientsOverview, deleteClient, deleteInstance, listClients, testClient } from "../clients/api";
import { deleteVaultEntry, listVault, type VaultEntry } from "../vault/api";
import { type CatalogModule, type Marketplace, type ModulePublication, type ModuleUpdate, marketplaceApi } from "./api";

type StatusTone = "success" | "warning" | "danger" | "info" | "neutral";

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
  /**
   * Skill sur lequel le module s’appuie, et ce qu’il faut en savoir : problème de `check`, ou skill de l’espace qui
   * n’est pas celui livré avec le module (gardé tel quel). Absent pour un module sans skill.
   */
  /** Skill du module ; `source` : d’où vient la copie livrée avec un module installé (APM et sa version, ou l’espace de l’auteur). */
  skill?: {
    name: string;
    problems: string[];
    source?: string | null;
    /** Le skill a un `alfred.skill.json` lisible : sans lui, ses scripts ne deviennent pas des fonctions. */
    described?: boolean;
    /** Toutes les fonctions du skill : reçues par le module, refusées (avec la raison), ou scripts non décrits. */
    functions?: SkillFunctionEntry[];
  } | null;
  /** Autres skills que l’agent de ses pages peut suivre (`skills` de module.json). */
  skills?: string[];
  /** Le seul état montré dans la liste : le plus important. */
  status: { label: string; tone: StatusTone };
}

/** Une fonction du skill d’un module, telle que le cœur la voit (`skill_modules::skill_functions`). */
interface SkillFunctionEntry {
  id: string;
  /** Chemin du script dans le dossier du skill. */
  file?: string;
  state: "exposed" | "refused";
  /** Fonction qu’Alfred a déduite du script, sans `alfred.skill.json` : appelée avec `args` et `stdin`. */
  inferred?: boolean;
  /** Pour `refused` : pourquoi Alfred ne la prend pas. */
  reason?: string;
}

/** Un module d’un marketplace, avec le marketplace qui le propose. */
export interface CatalogEntry {
  key: string;
  marketplace: Marketplace;
  module: CatalogModule;
}

/** Ce qu’un marketplace a répondu : ses modules, ou pourquoi il n’a pas pu être lu (ses modules connus restent). */
export interface CatalogSource {
  entries?: CatalogEntry[];
  error?: string;
}

/** Dossier du poste accordé à un module. */
export interface GrantedFolder {
  id: string;
  path: string;
  label: string;
  grantedAt: string;
  grantedBy: "user" | "agent";
}

/** Outil en ligne de commande d’un module (`module_cli.rs`) : trouvé ou non sur ce poste, et sa version. */
export interface ModuleCli {
  name: string;
  command: string;
  path: string | null;
  /** Le programme a été choisi par l’utilisateur. */
  chosen: boolean;
  version: string | null;
  expected: string | null;
  state: "ok" | "missing" | "outdated" | "unknownVersion";
  /** Commande d’installation pour ce système ; Alfred ne la lance jamais (sous Windows, il propose Scoop). */
  install: string | null;
  /** Commandes d’installation déclarées, par système (`mac`, `windows`, `linux`). */
  installs: Record<string, string>;
  allow: string[];
  fromSkill: boolean;
  /** Sous Windows, le paquet Scoop qui installe l’outil manquant ou trop vieux (onboarding). */
  scoop?: string | null;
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
  "events:lagged",
  "updatePolicy:changed",
];
export const BATCH_MS = 250;
/** Une rafale continue ne retarde pas la relecture au-delà de cette attente (ms). */
const BATCH_MAX_WAIT_MS = 1_000;
const CHECK_INTERVAL_MS = 30 * 60 * 1000;

/** Parties lues séparément : une partie en échec ne vide ni ne retient les autres. */
export type ModulesPart =
  | "overview"
  | "updates"
  | "publications"
  | "marketplaces"
  | "catalog"
  | "accounts"
  | "python"
  | "folders"
  | "cli";

interface ModulesState {
  /** `undefined` avant la première lecture. */
  overview: ModuleOverview[] | undefined;
  updates: ModuleUpdate[];
  publications: ModulePublication[];
  marketplaces: Marketplace[] | undefined;
  /** `undefined` tant que le catalogue n’a pas été demandé. */
  catalog: CatalogEntry[] | undefined;
  /** Chaque marketplace à part, dès sa réponse : un marketplace muet ne retient pas les autres. */
  sources: Record<string, CatalogSource>;
  accounts: Accounts | undefined;
  python: PythonEnv[];
  /** Dossiers accordés, par module, pour les fiches ouvertes. */
  folders: Record<string, GrantedFolder[]>;
  /** Outils en ligne de commande, par module, pour les fiches ouvertes. Lus à l’ouverture (chacun lance `--version`). */
  cli: Record<string, ModuleCli[]>;
  /** Lecture en cours, avec des données déjà là. */
  loading: boolean;
  /** Dernier échec de lecture, ou `undefined` ; les parties lues restent affichées. */
  error: string | undefined;
  /** Échec de lecture de chaque partie ; une partie absente a réussi sa dernière lecture. */
  failures: Partial<Record<ModulesPart, string>>;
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
  /** Lit l’état des outils en ligne de commande d’un module (fiche ouverte). */
  loadCli: (module: string) => Promise<void>;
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
  rollback: (module: string) => marketplaceApi.rollback(module),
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
  /** Dossier choisi par l’utilisateur dans le sélecteur du système : c’est son accord. */
  grantFolder: (module: string, path: string) => invoke<GrantedFolder>("folders.grant", { module, path }),
  /** Programme d’un outil choisi par l’utilisateur dans le sélecteur du système, ou `null` pour l’oublier. */
  chooseCli: (module: string, name: string, path: string | null) => invoke("cli.choose", { module, name, path }),
  installCliWithScoop: (module: string, name: string) => invoke("cli.installScoop", { module, name }),
  testAccount: (client: string, instance?: string) => testClient(client, instance),
  deleteAccount: (client: string, instance?: string) =>
    instance ? deleteInstance(client, instance) : deleteClient(client),
  deleteVault: (id: string) => deleteVaultEntry(id),
};

let generation = 0;
/** Dernière lecture affichée de chaque partie : une réponse plus ancienne, arrivée après, ne la remplace pas. */
const applied: Partial<Record<ModulesPart, number>> = {};
let catalogWanted = false;

const ORDER: ModulesPart[] = [
  "overview",
  "marketplaces",
  "accounts",
  "updates",
  "catalog",
  "publications",
  "python",
  "folders",
  "cli",
];

/** Les échecs après la lecture d’une partie, et celui à montrer. */
function withFailure(current: ModulesState["failures"], part: ModulesPart, failure: string | undefined) {
  const failures: ModulesState["failures"] = { ...current };
  if (failure === undefined) delete failures[part];
  else failures[part] = failure;
  const first = ORDER.find((candidate) => failures[candidate] !== undefined);
  return { failures, error: first ? failures[first] : undefined };
}

/** Lit une partie et l’affiche dès son arrivée ; un échec garde la dernière valeur et se voit dans `error`. */
async function readPart<T>(
  part: ModulesPart,
  request: number,
  read: () => Promise<T>,
  show: (value: T) => Partial<ModulesState>,
): Promise<T | undefined> {
  const settle = (patch: Partial<ModulesState>, failure: string | undefined) => {
    if (request < (applied[part] ?? 0)) return;
    applied[part] = request;
    useModules.setState((state) => ({ ...patch, ...withFailure(state.failures, part, failure) }));
  };
  try {
    const value = await read();
    settle(show(value), undefined);
    return value;
  } catch (failure) {
    settle({}, errorMessage(failure));
    return undefined;
  }
}

/** Le catalogue : chaque marketplace s’affiche dès qu’il est lu ; un marketplace en échec garde ses lignes. */
function readCatalog(marketplaces: Marketplace[], request: number) {
  return readPart(
    "catalog",
    request,
    async () => {
      const known = useModules.getState().catalog ?? [];
      const failed: string[] = [];
      const answer = (id: string, source: CatalogSource) => {
        if (request < (applied.catalog ?? 0)) return;
        useModules.setState(({ sources }) => ({ sources: { ...sources, [id]: { ...sources[id], ...source } } }));
      };
      const lists = await Promise.all(
        marketplaces.map(async (marketplace) => {
          try {
            const modules = await marketplaceApi.modules(marketplace.id);
            const entries = modules.map(
              (module: CatalogModule): CatalogEntry => ({
                key: `${marketplace.id}/${module.id}`,
                marketplace,
                module,
              }),
            );
            answer(marketplace.id, { entries, error: undefined });
            return entries;
          } catch (failure) {
            answer(marketplace.id, { error: errorMessage(failure) });
            failed.push(messages().modules.store.marketplaceFailed(marketplace.name, errorMessage(failure)));
            return known.filter((entry) => entry.marketplace.id === marketplace.id);
          }
        }),
      );
      const catalog = lists.flat();
      if (failed.length === 0) return catalog;
      if (request >= (applied.catalog ?? 0)) useModules.setState({ catalog });
      throw new Error(failed.join(" · "));
    },
    (catalog) => ({ catalog }),
  );
}

/** Dossiers d’un module, pour sa fiche ; un échec garde les dossiers connus. */
const readFolders = (module: string) => invoke<GrantedFolder[]>("folders.list", { module });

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
  sources: {},
  accounts: undefined,
  python: [],
  folders: {},
  cli: {},
  loading: false,
  error: undefined,
  failures: {},
  updatedAt: undefined,
  checking: false,

  async reload() {
    const request = ++generation;
    set({ loading: true });
    await Promise.all([
      readOverview(request),
      readSources(request, () => marketplaceApi.updates(false)),
      readPart("publications", request, marketplaceApi.publications, (publications) => ({ publications })),
      readPart(
        "accounts",
        request,
        async () => {
          const [clients, vault] = await Promise.all([listClients(), listVault()]);
          return { clients, vault };
        },
        (accounts) => ({ accounts }),
      ),
      readPart(
        "python",
        request,
        () => invoke<{ envs: PythonEnv[] }>("python.envs"),
        ({ envs }) => ({ python: envs }),
      ),
      // Les seules fiches ouvertes : le cœur n’a pas de lecture groupée pour une partie des modules.
      ...Object.keys(get().folders).map((module) => get().loadFolders(module)),
    ]);
    if (request === generation) set({ loading: false });
  },

  async check() {
    if (get().checking) return;
    set({ checking: true });
    let updates: ModuleUpdate[] | undefined;
    try {
      // Un marketplace injoignable garde son erreur dans la liste ; les autres sont vérifiés quand même.
      updates = await marketplaceApi.updates(true);
    } catch (failure) {
      notify({ title: messages().modules.store.checkFailed, description: errorMessage(failure), tone: "error" });
    } finally {
      set({ checking: false });
    }
    // La vérification réseau n’émet aucun événement. Elle ne change que ce qui vient des marketplaces : le reste
    // (comptes, coffre, Python, dossiers, publications) n’est pas relu.
    const request = ++generation;
    const checked = updates;
    await Promise.all([
      readOverview(request),
      readSources(request, checked ? async () => checked : () => marketplaceApi.updates(false)),
    ]);
    if (request === generation) set({ loading: false });
  },

  async loadCatalog() {
    catalogWanted = true;
    const request = ++generation;
    const known = get().marketplaces;
    const marketplaces =
      known ??
      (await readPart("marketplaces", request, marketplaceApi.list, (list) => ({ marketplaces: list }))) ??
      get().marketplaces;
    if (marketplaces) await readCatalog(marketplaces, request);
  },

  async loadCli(module) {
    try {
      const tools = await invoke<ModuleCli[]>("cli.list", { module });
      set((state) => ({ cli: { ...state.cli, [module]: tools }, ...withFailure(state.failures, "cli", undefined) }));
    } catch (failure) {
      // Les outils connus restent ; l’échec se voit.
      const text = errorMessage(failure);
      set((state) => withFailure(state.failures, "cli", text));
    }
  },

  async loadFolders(module) {
    try {
      const folders = await readFolders(module);
      set((state) => ({
        folders: { ...state.folders, [module]: folders },
        ...withFailure(state.failures, "folders", undefined),
      }));
    } catch (failure) {
      // Les dossiers connus restent ; l’échec se voit.
      const text = errorMessage(failure);
      set((state) => withFailure(state.failures, "folders", text));
    }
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

/** L’état des modules, calculé par le cœur ; un partage qui passe en échec prévient. */
async function readOverview(request: number) {
  const before = useModules.getState().overview;
  const read = await readPart(
    "overview",
    request,
    () => invoke<{ modules: ModuleOverview[] }>("modules.overview"),
    ({ modules }) => ({ overview: modules, updatedAt: Date.now() }),
  );
  if (!read || useModules.getState().overview !== read.modules) return;
  for (const failed of newShareFailures(before, read.modules)) {
    const t = messages();
    notify({
      title: t.teamSync.failed(failed.name),
      description: failed.share?.lastError ?? undefined,
      tone: "error",
      source: t.modules.store.source,
      action: { label: t.modules.store.openCard, run: () => openModulesHook.current?.(failed.module) },
    });
  }
}

/** Ce qui vient des marketplaces : les mises à jour, les marketplaces branchés, et le catalogue s’il est ouvert. */
async function readSources(request: number, updates: () => Promise<ModuleUpdate[]>) {
  await Promise.all([
    readPart("updates", request, updates, (list) => ({ updates: list })),
    readPart("marketplaces", request, marketplaceApi.list, (marketplaces) => ({ marketplaces })).then((marketplaces) =>
      catalogWanted && marketplaces ? readCatalog(marketplaces, request) : undefined,
    ),
  ]);
}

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
    let waitingSince: number | undefined;
    const schedule = () => {
      const now = Date.now();
      waitingSince ??= now;
      clearTimeout(timer);
      timer = setTimeout(
        () => {
          waitingSince = undefined;
          void useModules.getState().reload();
        },
        Math.min(BATCH_MS, Math.max(0, waitingSince + BATCH_MAX_WAIT_MS - now)),
      );
    };
    const stops = EVENTS.map((name) => onNativeEvent(name, schedule));
    // Un autre espace de travail : les modules et les comptes du précédent ne s’affichent plus, puis tout se relit.
    stops.push(
      useShell.subscribe((state, before) => {
        if (state.snapshot?.path === before.snapshot?.path || !before.snapshot) return;
        forgetModules();
        schedule();
      }),
    );
    // Ce que le cœur sait déjà, tout de suite ; le réseau en arrière-plan.
    void useModules.getState().reload();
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

/** Oublie tout ce qui a été lu ; une lecture en cours ne s’affichera plus. */
function forgetModules() {
  generation++;
  for (const part of ORDER) applied[part] = generation + 1;
  generation++;
  useModules.setState({
    overview: undefined,
    updates: [],
    publications: [],
    marketplaces: undefined,
    catalog: undefined,
    sources: {},
    accounts: undefined,
    python: [],
    folders: {},
    cli: {},
    loading: false,
    error: undefined,
    failures: {},
    updatedAt: undefined,
  });
}

/** Remet la couche à zéro (tests). */
export function resetModules() {
  stop?.();
  stop = undefined;
  users = 0;
  catalogWanted = false;
  forgetModules();
  useModules.setState({ checking: false });
}
