import { create } from "zustand";
import { messages } from "../i18n";
import { errorMessage } from "../lib/errors";
import { holdUntilSpaceReopened, invoke, onNativeEvent } from "../lib/native";
import type { AppInfo, Snapshot } from "../lib/types";
import { onCoreCatchUp } from "./coreLag";
import { type CreatorAccess, creationBlocked } from "./creatorAccess";
import { isTabHidden } from "./navigationLayout";
import { notify } from "./notifications";
import { isSecondaryWindow, pageWindowReference } from "./pageWindowMode";

/** Espace déjà ouvert sur ce poste, proposé pour y revenir en un clic. */
export interface RecentSpace {
  path: string;
  name: string;
  openedAt: string;
}

const RECENT_KEY = "spaces.recent";

/**
 * Dernier espace affiché par la fenêtre principale, gardé dans la vue web : au lancement suivant, le menu et la
 * coquille s’affichent tout de suite avec lui, pendant que le cœur rouvre l’espace ; sa réponse le remplace.
 */
export const START_CACHE_KEY = "alfred.start";
type StartCache = { info: AppInfo; snapshot: Snapshot };

/**
 * Mode choisi par l’utilisateur, gardé dans la vue web pour les autres fenêtres, qui le suivent en direct : la pastille
 * et le calque (`features/pill/mode.ts`), les fenêtres détachées (`followMode`). Absent : le système.
 */
export const MODE_CACHE_KEY = "alfred.mode";

function keepMode(theme: Theme | null) {
  try {
    if (theme) localStorage.setItem(MODE_CACHE_KEY, theme);
    else localStorage.removeItem(MODE_CACHE_KEY);
  } catch (error) {
    console.warn("Mode choisi non gardé pour les autres fenêtres :", error);
  }
}

/** Le système change, ou une autre fenêtre choisit un mode : celle-ci le prend, sans réécrire la préférence. */
function followMode(): () => void {
  const system = window.matchMedia("(prefers-color-scheme: dark)");
  const onSystem = () => {
    const { themeFollowsSystem, snapshot } = useShell.getState();
    if (!themeFollowsSystem) return;
    applyTheme(systemTheme(), snapshot?.accent);
    useShell.setState({ theme: systemTheme() });
  };
  const onStorage = (event: StorageEvent) => {
    if (event.key !== MODE_CACHE_KEY) return;
    const { newValue } = event;
    const chosen = newValue === "light" || newValue === "dark" ? newValue : null;
    const theme = chosen ?? systemTheme();
    applyTheme(theme, useShell.getState().snapshot?.accent);
    useShell.setState({ theme, themeFollowsSystem: chosen === null });
  };
  system.addEventListener("change", onSystem);
  window.addEventListener("storage", onStorage);
  return () => {
    system.removeEventListener("change", onSystem);
    window.removeEventListener("storage", onStorage);
  };
}

function readStartCache(): StartCache | undefined {
  if (isSecondaryWindow()) return undefined;
  let text: string | null;
  try {
    text = localStorage.getItem(START_CACHE_KEY);
  } catch (error) {
    console.warn("Dernier espace connu illisible :", error);
    return undefined;
  }
  if (!text) return undefined;
  try {
    const cached = JSON.parse(text) as Partial<StartCache>;
    if (cached.info && cached.snapshot?.path) return cached as StartCache;
  } catch (error) {
    console.warn("Dernier espace connu illisible, ignoré :", error);
  }
  localStorage.removeItem(START_CACHE_KEY);
  return undefined;
}

function keepStartCache(info: AppInfo | null, snapshot: Snapshot | null | undefined) {
  try {
    if (snapshot && info) localStorage.setItem(START_CACHE_KEY, JSON.stringify({ info, snapshot }));
    else if (snapshot === null) localStorage.removeItem(START_CACHE_KEY);
  } catch (error) {
    // Vue web pleine ou fermée : le prochain lancement attendra le cœur, comme sans cache.
    console.warn("Dernier espace connu non gardé :", error);
  }
}

/** Vrai pendant `start()` : `space.restore` rend lui-même l’espace, les annonces du cœur ne le relisent pas. */
let restoring = false;
const RECENT_LIMIT = 10;

/** Préférence secondaire : sa lecture en échec ne retient ni ne remplace l’affichage (`undefined` : pas lue). */
const preference = async <T>(key: string): Promise<T | null | undefined> => {
  try {
    return await invoke<T | null>("settings.get", { key });
  } catch (error) {
    console.warn(`Préférence « ${key} » non lue :`, error);
    return undefined;
  }
};

/** Préférences secondaires lues en un appel ; `undefined` : pas lues. */
const preferences = async (keys: string[]): Promise<Record<string, unknown> | undefined> => {
  try {
    return await invoke<Record<string, unknown>>("settings.getMany", { keys });
  } catch (error) {
    console.warn(`Préférences « ${keys.join(", ")} » non lues :`, error);
    return undefined;
  }
};

const SIDEBAR_KEY = "shell.sidebarCollapsed";
const PROFILE_KEY = "shell.profile";

/**
 * Profil de la personne : `user` se sert d’Alfred et des pages de ses modules ; `creator` a en plus Plugins et
 * Activité (création des modules) et les conversations rangées par page. Gardé d’une fois à l’autre ; `user` par défaut.
 */
export type Profile = "user" | "creator";
const isProfile = (value: unknown): value is Profile => value === "user" || value === "creator";

/**
 * Le profil créateur est-il en vigueur ? Choisi, et sans refus des marketplaces. Pendant la première vérification, le
 * profil choisi s’affiche déjà ; le cœur, lui, n’accorde rien avant la réponse.
 */
export const isCreator = (state: Pick<ShellState, "profile" | "creatorAccess">): boolean =>
  state.profile === "creator" && state.creatorAccess?.allowed !== false;

/** Enregistre une préférence déjà appliquée à l’écran ; un refus se signale. */
const keepPreference = (key: string, value: unknown, title: string) =>
  invoke("settings.set", { key, value }).catch((error: unknown) => {
    notify({
      title,
      description: errorMessage(error),
      tone: "error",
      dedupeKey: `préférence:${key}`,
    });
  });

export type View =
  | { kind: "agent" }
  | { kind: "modules" }
  | { kind: "activity" }
  /** « Nouvel agent », ouvert par le « + » de la section Agents (AP-105). */
  | { kind: "newAgent" }
  | { kind: "section"; id: string }
  | { kind: "settings" };
export type Theme = "light" | "dark";

/** Entrée d’une zone du menu ouverte dans une page. */
interface OpenedEntry {
  id: string;
  label: string;
  /** Page dont la zone porte l’entrée (`module/page`). */
  zone: string;
}

interface ShellState {
  info: AppInfo | null;
  /** `undefined` tant que le backend n’a pas répondu ; `null` quand aucun espace n’est ouvert. */
  snapshot: Snapshot | null | undefined;
  /** Change à chaque modification de l’espace : les cadres se rechargent sur cette valeur. */
  revision: number;
  startupError: string | null;
  view: View;
  /** Vue restée derrière la fenêtre des Réglages, rendue quand on la ferme. */
  behind: Exclude<View, { kind: "settings" }>;
  /** Onglet affiché par section (`module/section` → `module/page`) ; « réglages » pour les Réglages. */
  activeTab: Record<string, string>;
  /**
   * Onglet ouvert sur un élément affiché par section (`openViews.ts`) ; `activeTab` porte alors la page qu’il montre.
   * Choisir un onglet fixe, ou ouvrir une page de la section, l’efface.
   */
  activeView: Record<string, string>;
  panelHidden: Record<string, boolean>;
  /** Conversation d’agent affichée dans le panneau de droite d’une page (`module/page` → conversation). */
  agentPanel: Record<string, string>;
  /** Conversation affichée par une page agent (`module/page` → conversation). */
  pageConversation: Record<string, string>;
  /** Dernière reprise (« Repartir d’ici ») faite depuis une page : l’emplacement de l’origine la montre. */
  forked: { page: string; from: string; to: string } | null;
  /** Conversations montrées par un emplacement de page (`agentSlots.tsx`), avec leur nombre d’emplacements. */
  embedded: Record<string, number>;
  /**
   * Entrée du menu ouverte dans une page (`module/page` → entrée) : la page la lit dans `usePageContext().entry`.
   * Ouvrir la section par son entrée l’efface.
   */
  activeEntry: Record<string, OpenedEntry>;
  sidebarCollapsed: boolean;
  /** Profil choisi (utilisateur ou créateur) ; `null` tant que la préférence n’est pas lue. Voir `isCreator`. */
  profile: Profile | null;
  /** Droit de créer, demandé aux marketplaces ; `null` tant que le cœur n’a rien dit. */
  creatorAccess: CreatorAccess | null;
  /** Espaces ouverts récemment, le plus récent d’abord (celui ouvert compris). */
  recentSpaces: RecentSpace[];
  /** Retire un espace de la liste des récents, sans rien supprimer sur le disque. */
  forgetSpace: (path: string) => void;
  /** Nouveau nom d’un espace de la liste des récents (renommé sans être ouvert). */
  renameRecent: (path: string, name: string) => void;
  theme: Theme;
  /** Vrai quand le thème suit celui du système plutôt qu’un choix de l’utilisateur. */
  themeFollowsSystem: boolean;
  start: () => Promise<void>;
  refresh: () => Promise<void>;
  /** `existing` : un espace déjà connu (liste des récents), refusé si son dossier n’en est plus un. */
  openSpace: (path: string, name?: string, options?: { existing?: boolean }) => Promise<void>;
  closeSpace: () => Promise<void>;
  setView: (view: View) => void;
  /** Ferme la fenêtre des Réglages et revient à la vue d’où elle a été ouverte. */
  closeSettings: () => void;
  setActiveTab: (section: string, page: string) => void;
  /** Affiche l’onglet d’élément `key` d’une section, qui montre la page `page`. */
  showView: (section: string, key: string, page: string) => void;
  clearActiveView: (section: string) => void;
  openPage: (reference: string) => void;
  /** Ouvre `page` avec l’entrée du menu `entry` (venue de la zone de la page `zone`). */
  openEntry: (page: string, entry: OpenedEntry) => void;
  /** Efface l’entrée ouverte des pages d’une section (ouverte par son entrée du menu). */
  clearEntries: (pages: string[]) => void;
  togglePanel: (page: string) => void;
  setPanelVisible: (page: string, visible: boolean) => void;
  showPageConversation: (page: string, conversation: string, forkedFrom?: string) => void;
  showEmbedded: (conversation: string, shown: boolean) => void;
  showAgentPanel: (page: string, conversation: string) => void;
  closeAgentPanel: (page: string) => void;
  toggleSidebar: () => void;
  setProfile: (profile: Profile) => void;
  /** Redemande le droit de créer aux marketplaces. */
  checkCreatorAccess: () => Promise<void>;
  /** `null` : suivre le thème du système. */
  setTheme: (theme: Theme | null) => void;
}

/** Copie de `record` sans la clé `key` (la même si elle n’y est pas). */
function without(record: Record<string, string>, key: string): Record<string, string> {
  if (!(key in record)) return record;
  const { [key]: _gone, ...rest } = record;
  return rest;
}

function systemTheme(): Theme {
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function applyTheme(theme: Theme, accent: string | null | undefined) {
  document.documentElement.dataset.theme = theme;
  if (accent) document.documentElement.dataset.accent = accent;
  else delete document.documentElement.dataset.accent;
}

/** Les écritures de l’agent arrivent en rafale : une relecture au calme, une seconde au plus après la première. */
const REFRESH_DELAY = 150;
const REFRESH_MAX_WAIT = 1_000;
let refreshTimer: ReturnType<typeof setTimeout> | undefined;
let refreshWaitingSince: number | undefined;

function scheduleRefresh() {
  const now = Date.now();
  refreshWaitingSince ??= now;
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(
    () => {
      refreshWaitingSince = undefined;
      useShell
        .getState()
        .refresh()
        .catch((error: unknown) => {
          notify({
            title: messages().shell.preferences.spaceNotReread,
            description: errorMessage(error),
            tone: "error",
            dedupeKey: "espace:relecture",
            action: { label: messages().shell.page.retry, run: scheduleRefresh },
          });
        });
    },
    Math.min(REFRESH_DELAY, Math.max(0, refreshWaitingSince + REFRESH_MAX_WAIT - now)),
  );
}

/** Relectures de l’espace : une réponse plus ancienne que celle affichée, ou d’un espace quitté, ne s’affiche pas. */
let snapshotSequence = 0;
let snapshotApplied = 0;
const snapshotRequest = () => ++snapshotSequence;
/** Gestes affichés mais pas encore écrits par le cœur : une relecture montrerait l’état d’avant. */
let pendingGestures = 0;
/** Une relecture est arrivée pendant un geste : elle est refaite à la fin. */
let missedRead = false;
function snapshotArrives(request: number): boolean {
  if (pendingGestures > 0) {
    missedRead = true;
    return false;
  }
  if (request < snapshotApplied) return false;
  snapshotApplied = request;
  return true;
}
/** L’espace affiché change d’un coup (ouvert, fermé) : les relectures en cours ne comptent plus. */
const snapshotReplaced = () => {
  snapshotApplied = ++snapshotSequence;
};

/**
 * Un geste de l’utilisateur s’affiche avant que le cœur l’ait écrit (masquer une page, réordonner). Une relecture
 * partie avant l’écriture remettait l’ancien état : la page masquée revenait. Tant que `release` n’est pas appelé,
 * aucune relecture ne s’affiche ; ensuite, seules celles parties après l’écriture. La relecture écartée est refaite.
 */
export function holdSnapshot(): () => void {
  pendingGestures += 1;
  return () => {
    pendingGestures -= 1;
    snapshotReplaced();
    if (pendingGestures > 0 || !missedRead) return;
    missedRead = false;
    scheduleRefresh();
  };
}

/** Relit l’espace sans recharger les pages (données d’exemple, instances). */
function rereadSnapshot() {
  if (!useShell.getState().snapshot) return;
  const request = snapshotRequest();
  void invoke<Snapshot>("space.snapshot").then(
    (snapshot) => {
      if (snapshotArrives(request)) useShell.setState({ snapshot });
    },
    (error: unknown) => console.warn("Espace non relu :", error),
  );
}

/** Ce que le cœur sait déjà du droit de créer, sans attendre le réseau ; la suite arrive par `creator:access`. */
async function readCreatorAccess() {
  const before = useShell.getState().creatorAccess;
  const known = await invoke<CreatorAccess>("creator.access");
  // Une annonce arrivée entre-temps est plus récente.
  if (useShell.getState().creatorAccess === before) useShell.setState({ creatorAccess: known });
}

let stopListening: Array<() => void> = [];

/** Tauri crée la fenêtre avant le `setup` qui enregistre l’état du cœur : un appel trop tôt est refusé ainsi. */
const NOT_READY = /not managed|\.manage\(\)/i;
/** Refus du cœur quand aucun espace n’est ouvert (`state.rs`). */
const NO_SPACE = /aucun espace de travail n’est ouvert/i;
/** Attente du cœur au démarrage : 60 essais espacés de 250 ms, soit 15 s au plus. */
export const BACKEND_WAIT = { tries: 60, delayMs: 250 };

/**
 * `app.info`, une fois le cœur prêt. Sans cette attente, le premier démarrage échouait en debug : aucun espace récent
 * n’était lu, l’accueil complet s’affichait et restait par-dessus l’espace rouvert.
 */
async function backendInfo(): Promise<AppInfo> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await invoke<AppInfo>("app.info");
    } catch (error) {
      const message = errorMessage(error);
      if (!NOT_READY.test(message) || attempt >= BACKEND_WAIT.tries) throw error;
      await new Promise((resolve) => setTimeout(resolve, BACKEND_WAIT.delayMs));
    }
  }
}

export const useShell = create<ShellState>((set, get) => ({
  info: null,
  snapshot: undefined,
  revision: 0,
  startupError: null,
  view: { kind: "agent" },
  behind: { kind: "agent" },
  activeTab: {},
  activeView: {},
  panelHidden: {},
  agentPanel: {},
  pageConversation: {},
  forked: null,
  embedded: {},
  activeEntry: {},
  sidebarCollapsed: false,
  profile: null,
  creatorAccess: null,
  recentSpaces: [],
  theme: systemTheme(),
  themeFollowsSystem: true,

  async start() {
    const cached = readStartCache();
    let reopened = () => {};
    if (cached) {
      holdUntilSpaceReopened(new Promise<void>((resolve) => (reopened = resolve)));
      applyTheme(get().theme, cached.snapshot.accent);
      set({ info: cached.info, snapshot: cached.snapshot });
    }
    restoring = true;
    try {
      const info = await backendInfo();
      // Chaque préférence s’applique dès qu’elle arrive ; aucune ne retient l’espace, ni ne l’empêche de s’afficher.
      const startedTheme = get().theme;
      const startedFollowing = get().themeFollowsSystem;
      void preference<Theme>("appearance.theme").then((theme) => {
        // Pas lue, ou choisie entre-temps par l’utilisateur : ce qui est à l’écran reste.
        if (theme === undefined || get().theme !== startedTheme || get().themeFollowsSystem !== startedFollowing)
          return;
        const resolved = theme ?? systemTheme();
        applyTheme(resolved, get().snapshot?.accent);
        keepMode(theme);
        set({ theme: resolved, themeFollowsSystem: theme === null });
      });
      const startedCollapsed = get().sidebarCollapsed;
      // Les préférences du menu et les espaces récents, lus ensemble. Sans profil gardé, `user` (sauf si déjà choisi
      // entre-temps).
      const recent = preferences([SIDEBAR_KEY, PROFILE_KEY, RECENT_KEY]).then((values) => {
        const spaces = values?.[RECENT_KEY];
        if (Array.isArray(spaces) && get().recentSpaces.length === 0) set({ recentSpaces: spaces });
        const profile = values?.[PROFILE_KEY];
        if (isProfile(profile)) set({ profile });
        else if (get().profile === null) set({ profile: "user" });
        const collapsed = values?.[SIDEBAR_KEY];
        if (typeof collapsed === "boolean" && get().sidebarCollapsed === startedCollapsed)
          set({ sidebarCollapsed: collapsed });
      });
      listenToCore();
      void readCreatorAccess().catch((error: unknown) => console.warn("Droit de créer non lu :", error));
      const request = snapshotRequest();
      // Une fenêtre de page relit l’espace que la fenêtre principale a ouvert, sans le rouvrir. Seul le refus « aucun
      // espace ouvert » vaut `null` ; toute autre panne part dans `startupError`, que la fenêtre affiche.
      const snapshot = isSecondaryWindow()
        ? await invoke<Snapshot>("space.snapshot").catch((error: unknown) => {
            if (NO_SPACE.test(errorMessage(error))) return null;
            throw error;
          })
        : await invoke<Snapshot | null>("space.restore");
      // Sans espace à rouvrir, l’accueil dépend des espaces récents (premier démarrage ou non) : il les attend.
      if (!snapshot) await recent;
      applyTheme(get().theme, snapshot?.accent);
      // Le même espace que celui déjà affiché depuis le cache : rien ne se redessine.
      const unchanged = cached && JSON.stringify(snapshot) === JSON.stringify(cached.snapshot);
      if (snapshotArrives(request) && !unchanged) set({ info, snapshot, startupError: null });
      else set({ info, startupError: null });
      if (snapshot && !isSecondaryWindow()) rememberSpace(snapshot);
    } catch (error) {
      // Une fenêtre secondaire garde l’espace déjà reçu, s’il y en a un ; la fenêtre principale montre l’accueil, avec
      // l’erreur.
      const kept = isSecondaryWindow() ? (get().snapshot ?? null) : null;
      set({ startupError: errorMessage(error), snapshot: kept });
    } finally {
      restoring = false;
      reopened();
    }
  },

  async refresh() {
    if (!get().snapshot) return;
    // Les migrations écrites par l’agent passent dès qu’elles apparaissent : la page qui en dépend peut s’afficher.
    const request = snapshotRequest();
    await invoke("db.applyMigrations").catch((error: unknown) => console.warn("Migrations non appliquées :", error));
    const snapshot = await invoke<Snapshot>("space.snapshot");
    if (!snapshotArrives(request)) return;
    applyTheme(get().theme, snapshot.accent);
    set((state) => ({ snapshot, revision: state.revision + 1 }));
    // Un espace renommé garde son nouveau nom dans la liste des récents.
    const known = get().recentSpaces.find((space) => space.path === snapshot.path);
    if (known && known.name !== snapshot.name) rememberSpace(snapshot);
  },

  async openSpace(path, name, options) {
    const snapshot = await invoke<Snapshot>(
      "space.open",
      options?.existing ? { path, name, existing: true } : { path, name },
    );
    snapshotReplaced();
    applyTheme(get().theme, snapshot.accent);
    set((state) => ({ snapshot, revision: state.revision + 1, view: { kind: "agent" } }));
    rememberSpace(snapshot);
  },

  forgetSpace(path) {
    updateRecents((spaces) => spaces.filter((space) => space.path !== path));
  },

  renameRecent(path, name) {
    updateRecents((spaces) => spaces.map((space) => (space.path === path ? { ...space, name } : space)));
  },

  async closeSpace() {
    await invoke("space.close");
    snapshotReplaced();
    set({ snapshot: null, view: { kind: "agent" } });
  },

  setView: (view) =>
    set((state) => {
      const next = { view, behind: state.view.kind === "settings" ? state.behind : state.view };
      // Première ouverture d’une section : son premier onglet est retenu dans la même mise à jour, pas par l’effet de
      // la coquille après coup (un second rendu de toute la coquille).
      if (view.kind !== "section" || state.activeTab[view.id]) return next;
      const first = state.snapshot?.sections
        .find((section) => section.id === view.id)
        ?.pages.find((page) => !isTabHidden(state.snapshot, page));
      return first ? { ...next, activeTab: { ...state.activeTab, [view.id]: first.reference } } : next;
    }),
  closeSettings: () => set((state) => (state.view.kind === "settings" ? { view: state.behind } : {})),
  setActiveTab: (section, page) =>
    set((state) => ({
      activeTab: { ...state.activeTab, [section]: page },
      activeView: without(state.activeView, section),
    })),
  showView: (section, key, page) =>
    set((state) => ({
      activeTab: { ...state.activeTab, [section]: page },
      activeView: { ...state.activeView, [section]: key },
    })),
  clearActiveView: (section) =>
    set((state) => (state.activeView[section] ? { activeView: without(state.activeView, section) } : {})),

  openPage(reference) {
    const snapshot = get().snapshot;
    if (!snapshot) return;
    const find = (wanted: (page: string) => boolean) =>
      snapshot.sections.find((candidate) => candidate.pages.some((page) => wanted(page.reference)));
    // Une page d’une section par instance s’ouvre aussi sans instance : celle de la première copie.
    const section =
      find((page) => page === reference) ??
      (reference.includes("@") ? undefined : find((page) => page.startsWith(`${reference}@`)));
    if (section) {
      const target =
        section.pages.find((page) => page.reference === reference)?.reference ??
        section.pages.find((page) => page.reference.startsWith(`${reference}@`))?.reference ??
        reference;
      set((state) => ({
        view: { kind: "section", id: section.id },
        activeTab: { ...state.activeTab, [section.id]: target },
        activeView: without(state.activeView, section.id),
      }));
    } else if (snapshot.settingsPages.some((page) => page.reference === reference)) {
      set((state) => ({
        view: { kind: "settings" },
        behind: state.view.kind === "settings" ? state.behind : state.view,
        activeTab: { ...state.activeTab, réglages: reference },
      }));
    }
  },

  openEntry(page, entry) {
    get().openPage(page);
    set((state) => ({ activeEntry: { ...state.activeEntry, [page]: entry } }));
  },
  clearEntries: (pages) =>
    set((state) => {
      if (!pages.some((page) => state.activeEntry[page])) return {};
      const activeEntry = { ...state.activeEntry };
      for (const page of pages) delete activeEntry[page];
      return { activeEntry };
    }),

  togglePanel: (page) => set((state) => ({ panelHidden: { ...state.panelHidden, [page]: !state.panelHidden[page] } })),
  setPanelVisible: (page, visible) => set((state) => ({ panelHidden: { ...state.panelHidden, [page]: !visible } })),

  showPageConversation: (page, conversation, forkedFrom) =>
    set((state) => ({
      pageConversation: { ...state.pageConversation, [page]: conversation },
      ...(forkedFrom ? { forked: { page, from: forkedFrom, to: conversation } } : {}),
    })),
  showEmbedded: (conversation, shown) =>
    set((state) => {
      const { [conversation]: count = 0, ...rest } = state.embedded;
      const next = count + (shown ? 1 : -1);
      return { embedded: next > 0 ? { ...rest, [conversation]: next } : rest };
    }),
  showAgentPanel: (page, conversation) =>
    set((state) => ({
      agentPanel: { ...state.agentPanel, [page]: conversation },
      panelHidden: { ...state.panelHidden, [page]: false },
    })),
  closeAgentPanel: (page) =>
    set((state) => {
      const { [page]: _closed, ...agentPanel } = state.agentPanel;
      return { agentPanel };
    }),

  toggleSidebar() {
    const sidebarCollapsed = !get().sidebarCollapsed;
    set({ sidebarCollapsed });
    void keepPreference(SIDEBAR_KEY, sidebarCollapsed, messages().shell.preferences.menuNotSaved);
  },

  setProfile(profile) {
    const previous = get().profile;
    if (previous === profile) return;
    set({ profile });
    // Le cœur refuse le profil créateur sans droit d’écrire dans un marketplace : le profil d’avant revient.
    invoke("settings.set", { key: PROFILE_KEY, value: profile }).catch((error: unknown) => {
      if (get().profile === profile) set({ profile: previous });
      notify({
        title: messages().shell.preferences.profileNotSaved,
        description: errorMessage(error),
        tone: "error",
      });
    });
  },

  async checkCreatorAccess() {
    set({ creatorAccess: await invoke<CreatorAccess>("creator.check") });
  },

  setTheme(theme) {
    const resolved = theme ?? systemTheme();
    applyTheme(resolved, get().snapshot?.accent);
    keepMode(theme);
    set({ theme: resolved, themeFollowsSystem: theme === null });
    void keepPreference("appearance.theme", theme, messages().shell.preferences.themeNotSaved);
  },
}));

/** Suit les événements du cœur, avant même le premier affichage : un changement pendant le démarrage se voit. */
function listenToCore() {
  // Un second démarrage remplace les abonnements du premier : jamais deux relectures par événement.
  for (const stop of stopListening) stop?.();
  const { getState: get, setState: set } = useShell;
  stopListening = [onNativeEvent("space:changed", scheduleRefresh), followMode()];
  // Un autre espace ouvert (ou fermé) ailleurs, par le pont de développement par exemple : la fenêtre le suit,
  // plutôt que de montrer encore l’ancien pendant que ses écritures vont dans le nouveau.
  const switched = () => {
    if (pageWindowReference()) return;
    // Pendant le démarrage, `space.restore` rend lui-même l’espace ouvert.
    if (get().snapshot === undefined || restoring) return;
    const request = snapshotRequest();
    void invoke<Snapshot>("space.snapshot").then(
      (snapshot) => {
        if (!snapshotArrives(request) || snapshot.path === get().snapshot?.path) return;
        applyTheme(get().theme, snapshot.accent);
        set((state) => ({ snapshot, revision: state.revision + 1, view: { kind: "agent" } }));
      },
      () => {
        if (snapshotArrives(request)) set({ snapshot: null, view: { kind: "agent" } });
      },
    );
  };
  stopListening.push(onNativeEvent("space:switched", switched));
  // Données d’exemple activées ou quittées ailleurs (fiche du module, autre fenêtre) : la vue est relue, et seules
  // les pages du module se rechargent (leur adresse change).
  stopListening.push(onNativeEvent("examples:changed", rereadSnapshot));
  // Une instance ajoutée ou retirée change les sections par instance : le menu est relu, sans recharger les
  // pages ouvertes.
  stopListening.push(onNativeEvent("clients:changed", rereadSnapshot));
  // Événements perdus : `space:changed` ou `space:switched` en était peut-être. L’espace est relu une fois ; la
  // relecture complète (migrations, pages du module) ne part que si le code d’un module a changé.
  const caughtUp = async () => {
    const before = get().snapshot;
    if (before === undefined || restoring) return;
    const request = snapshotRequest();
    let snapshot: Snapshot;
    try {
      snapshot = await invoke<Snapshot>("space.snapshot");
    } catch (error) {
      const message = errorMessage(error);
      // Espace fermé ailleurs ; toute autre panne garde ce qui est affiché.
      if (!NO_SPACE.test(message)) throw error;
      if (before && !pageWindowReference() && snapshotArrives(request))
        set({ snapshot: null, view: { kind: "agent" } });
      return;
    }
    // Un autre espace : suivi comme à son ouverture (une fenêtre de page garde le sien).
    if (snapshot.path !== get().snapshot?.path) {
      switched();
      return;
    }
    if (!snapshotArrives(request)) return;
    const code = (from: Snapshot | null) => JSON.stringify(from?.modules.map((module) => [module.id, module.code]));
    if (code(snapshot) !== code(get().snapshot ?? null)) scheduleRefresh();
    else {
      applyTheme(get().theme, snapshot.accent);
      set({ snapshot });
    }
  };
  stopListening.push(onCoreCatchUp(caughtUp));
  stopListening.push(onNativeEvent("creator:access", (access) => set({ creatorAccess: access as CreatorAccess })));
}

/** Place l’espace ouvert en tête des récents, avec son nom du moment. */
function rememberSpace(snapshot: Pick<Snapshot, "path" | "name">) {
  updateRecents((spaces) =>
    [
      { path: snapshot.path, name: snapshot.name, openedAt: new Date().toISOString() },
      ...spaces.filter((space) => space.path !== snapshot.path),
    ].slice(0, RECENT_LIMIT),
  );
}

let recentWrites: Promise<unknown> = Promise.resolve();

/**
 * Change la liste des récents : tout de suite à l’écran, puis sur la liste enregistrée relue juste avant d’écrire.
 * Une autre interface (fenêtre de page, navigateur de développement) a pu la changer depuis : sa modification reste,
 * au lieu d’être écrasée par la copie gardée ici. Les écritures passent l’une après l’autre.
 */
function updateRecents(change: (spaces: RecentSpace[]) => RecentSpace[]) {
  useShell.setState({ recentSpaces: change(useShell.getState().recentSpaces) });
  recentWrites = recentWrites.then(async () => {
    const stored = await preference<RecentSpace[]>(RECENT_KEY);
    // La liste enregistrée n’a pas pu être lue : écrire celle d’ici effacerait peut-être des espaces.
    if (stored === undefined) return;
    const recentSpaces = change(Array.isArray(stored) ? stored : useShell.getState().recentSpaces);
    useShell.setState({ recentSpaces });
    await keepPreference(RECENT_KEY, recentSpaces, messages().shell.preferences.recentNotSaved);
  });
}

// Le profil créateur n’est plus en vigueur (droit retiré, marketplaces injoignables) : la fenêtre principale dit pourquoi.
if (typeof window !== "undefined" && !isSecondaryWindow())
  useShell.subscribe((state, previous) => {
    const withdrawn = (from: ShellState) => from.profile === "creator" && !isCreator(from);
    if (!withdrawn(state) || withdrawn(previous)) return;
    notify({
      title: messages().settings.profile.backToUser,
      description: creationBlocked(state.creatorAccess, messages()),
      tone: "warning",
      dedupeKey: "profil:droit",
    });
  });

// La fenêtre principale garde le dernier espace affiché pour son prochain lancement.
if (typeof window !== "undefined" && !isSecondaryWindow())
  useShell.subscribe((state, previous) => {
    if (state.snapshot !== previous.snapshot || state.info !== previous.info)
      keepStartCache(state.info, state.snapshot);
  });
