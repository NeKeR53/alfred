/**
 * Chargement de l’espace ouvert : ses conversations, ses choix par défaut et la conversation montrée. Un autre espace
 * remplace tout ; deux écrans qui chargent le même partagent la lecture.
 */

import { sessionStore } from "../../lib/localStore";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { useShell } from "../../shell/store";
import { ALFRED_AGENT } from "../roster/api";
import { loadError, withoutTurns } from "./conversationLoading";
import { validateHeaders } from "./conversationValidation";
import { core } from "./core";
import type { ConversationHeader } from "./model";
import type { AgentDefaults, AgentState, AgentStore } from "./storeTypes";
import { threadOf } from "./thread";
import type { TitlingModel } from "./titling";

export const DEFAULTS: AgentDefaults = { provider: "claude", autonomy: "ask", models: {} };

const SELECTED_KEY = "alfred.agents.selected";

export function rememberSelected(id: string | null) {
  try {
    if (id) sessionStore.write(SELECTED_KEY, id);
    else sessionStore.remove(SELECTED_KEY);
  } catch {
    // Stockage indisponible : la conversation ouverte n’est simplement pas retenue.
  }
}

function rememberedSelected(): string | null {
  try {
    return sessionStore.read(SELECTED_KEY);
  } catch {
    return null;
  }
}

interface SpaceLoadingDeps {
  agents: AgentStore;
  get: () => AgentState;
  set: (change: Partial<AgentState> | ((state: AgentState) => Partial<AgentState>)) => void;
  /** L’espace affiché est quitté : ce qui lui appartient se range avant que l’écran se vide. */
  leave: () => void;
  /** Les conversations sont affichées : les tâches de fond peuvent partir. */
  loaded: () => void;
}

export function createSpaceLoading({ agents, get, set, leave, loaded }: SpaceLoadingDeps) {
  /** Espace dont les conversations sont en mémoire ; `undefined` avant le premier chargement. */
  let loadedSpace: string | null | undefined;
  let loading: { space: string | null; promise: Promise<void> } | undefined;

  /** Lit les conversations et les choix par défaut de l’espace `spacePath`, et les affiche. */
  const loadSpace = async (spacePath: string | null) => {
    let headers: ConversationHeader[];
    let defaults: AgentDefaults | null;
    let titling: TitlingModel | null;
    try {
      const [list, saved] = await Promise.all([
        core.conversationsList<unknown>(),
        core.settingsGetMany<Record<string, unknown> | null>({ keys: ["agents.defaults", "agents.titling"] }),
      ]);
      // La file enregistrée revient à la session vivante à l’ouverture de la conversation, pas dans la liste.
      headers = validateHeaders(list).map(
        ({ queued: _queued, ...header }: ConversationHeader & { queued?: unknown }) => header,
      );
      defaults = (saved?.["agents.defaults"] as AgentDefaults | null | undefined) ?? null;
      titling = (saved?.["agents.titling"] as TitlingModel | null | undefined) ?? null;
    } catch {
      if (loadedSpace === spacePath) set({ loadError: loadError() });
      return;
    }
    // Un autre espace a été ouvert pendant la lecture : sa liste ne s’affiche pas par-dessus.
    if (loadedSpace !== spacePath) return;
    const showing = useShell.getState().view.kind === "agent" && !get().activeId;
    let selected: string | undefined;
    let adopted = false;
    set((state) => {
      // Une conversation déjà chargée garde son état vivant ; un tour resté « en cours » sur le disque est arrêté.
      const known = new Set(headers.map((header) => header.id));
      const unsaved = Object.values(state.loaded)
        .filter((conversation) => !known.has(conversation.id))
        .map(withoutTurns);
      const merged = [
        ...unsaved,
        ...headers.map((header) => {
          const live = state.loaded[header.id];
          if (live) return withoutTurns(live);
          return header.lastStatus === "running" ? { ...header, lastStatus: "cancelled" as const } : header;
        }),
      ];
      // La conversation ouverte est retenue pour la session, sinon c’est la plus récente, comme dans OneApp.
      if (showing) {
        // Le fil de l’agent qui était affiché (AP-15, AP-17), Alfred par défaut : jamais une conversation de son
        // historique (ancien échange, page, tâche), même retenue. Sans fil ni conversation à adopter, aucune n’est
        // choisie ici : la page crée le fil d’Alfred (`ensureThread`).
        const remembered = merged.find((header) => header.id === rememberedSelected() && !header.archived);
        const shown = threadOf(merged, remembered?.agent ?? ALFRED_AGENT);
        const { thread, adopt } = shown.thread || shown.adopt ? shown : threadOf(merged, ALFRED_AGENT);
        adopted = !thread && !!adopt;
        selected = thread?.id ?? adopt?.id;
      }
      return {
        headers: merged,
        defaults: { ...DEFAULTS, ...(defaults ?? {}) },
        titling,
        ready: true,
        loadError: undefined,
        ...(selected ? { activeId: selected } : {}),
      };
    });
    loaded();
    // Suivis : une conversation qui attendait un événement de module est relancée quand il arrive ; à chaque espace
    // ouvert, les suivis perdus avec leur session relancent aussi leur agent (AP-151).
    if (!isSecondaryWindow()) void import("./watches").then(({ bindAgentWatches }) => bindAgentWatches(agents));
    if (selected) await get().open(selected);
    // L’adoption n’écrit que dans la fenêtre principale : une fenêtre détachée ne marque pas le fil en même temps.
    if (selected && adopted && !isSecondaryWindow() && get().loaded[selected] && !get().loaded[selected]?.thread)
      get().update(selected, { thread: true });
  };

  const load = async (): Promise<void> => {
    // Un autre espace ouvert : ses conversations remplacent celles de l’espace quitté, sans rien en garder.
    const spacePath = useShell.getState().snapshot?.path ?? null;
    if (loadedSpace !== undefined && loadedSpace !== spacePath) {
      leave();
      rememberSelected(null);
      set({ headers: [], loaded: {}, runtime: {}, activeId: null, follow: {}, ready: false });
    }
    loadedSpace = spacePath;
    // Deux écrans qui chargent le même espace en même temps partagent la lecture.
    if (loading?.space === spacePath) return loading.promise;
    const promise = loadSpace(spacePath).finally(() => {
      if (loading?.promise === promise) loading = undefined;
    });
    loading = { space: spacePath, promise };
    return promise;
  };

  return {
    load,
    space: () => loadedSpace,
    /** La lecture en cours n’est plus partagée. */
    forget: () => {
      loading = undefined;
    },
  };
}
