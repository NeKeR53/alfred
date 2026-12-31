/** Ce que le magasin des conversations fait de lui-même, sans demande de l’utilisateur. */

import type { StoreApi } from "zustand";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { bindMainWindowClose } from "../../shell/windowClose";
import { ALFRED_AGENT, rosterStore } from "../roster/api";
import { isAgentConversation } from "./agentLabel";
import { backgroundWorkOf } from "./backgroundWork";
import { withoutMoved } from "./conversationSaving";
import { tables } from "./conversationTables";
import { validateHeaders } from "./conversationValidation";
import { core, coreEvents } from "./core";
import { usableProvider } from "./harness";
import { MINUTE_MS, nextMinute } from "./minute";
import { type ConversationHeader, cleanConversationTitle, hasRunningWork } from "./model";
import { useAgentPreferences } from "./panel/agentPreferences";
import { noteCardChange } from "./sessionOpening";
import type { createSessionRelease } from "./sessionRelease";
import type { createSpaceLoading } from "./spaceLoading";
import type { AgentDefaults, AgentState, AgentStore } from "./storeTypes";
import type { createThreadWriting } from "./threadWriting";
import { type TitlingModel, watchConversationTitles } from "./titling";
import { tracesStore } from "./traces";

const { sessions, saveTimers, movedTurns } = tables;

/** Durée de repos après laquelle la session CLI d’une conversation est fermée pour libérer son processus. */
export const IDLE_SESSION_MS = 10 * 60_000;

/** Ce qui part dans les archives d’un fil (`conversations.tidy`). */
interface ArchivedPart {
  id: string;
  turns: string[];
  archivedUntil: number;
  archives: unknown[];
}

/** Fenêtres secondaires qui recopient les conversations : elles peuvent montrer un fil que celle-ci ne montre pas. */
let mirrors = 0;
export function noteMirrors(count: number) {
  mirrors = count;
}

/** Rien à faire dans la première minute, puis une fois par heure. */
const TIDY_EVERY_MS = 60 * 60_000;
let nextTidy = 0;

let backgroundStarted = false;

/** Modèle de nommage : celui des réglages, sinon le modèle par défaut. */
function titlingModel(defaults: AgentDefaults, titling: TitlingModel | null | undefined): TitlingModel {
  if (titling?.provider) return titling;
  const provider = usableProvider(defaults.provider);
  return { provider, ...(defaults.models[provider] ?? {}) };
}

/** Entretien des fils : tâches de fond du magasin, et rangement des vieux échanges dans leurs archives. */
export function createThreadUpkeep({
  get,
  agents,
  set,
  writing: { current, commit, flushStream, patchConversation },
  save,
  isViewed,
  releaseIdleSessions,
  closeAllSessions,
  space: currentSpace,
}: {
  get: () => AgentState;
  agents: AgentStore;
  set: StoreApi<AgentState>["setState"];
  writing: ReturnType<typeof createThreadWriting>;
  save: (id: string) => Promise<boolean>;
  isViewed: (id: string) => boolean;
  releaseIdleSessions: ReturnType<typeof createSessionRelease>["releaseIdleSessions"];
  closeAllSessions: ReturnType<typeof createSessionRelease>["closeAllSessions"];
  space: () => ReturnType<ReturnType<typeof createSpaceLoading>["space"]>;
}) {
  /** Tâches de fond, lancées au premier chargement : libération des CLI au repos, nommage, fermeture de la fenêtre. */
  const startBackground = () => {
    if (backgroundStarted) return;
    backgroundStarted = true;
    // Une conversation qui a fini depuis longtemps libère son CLI ; son prochain message rouvre une session.
    setInterval(() => {
      nextMinute();
      void releaseIdleSessions(IDLE_SESSION_MS).catch(() => undefined);
      if (isSecondaryWindow() || Date.now() < nextTidy) return;
      nextTidy = Date.now() + TIDY_EVERY_MS;
      void tidyThreads().catch((error: unknown) => console.warn("Fils non rangés :", error));
    }, MINUTE_MS);
    // Péremption des sessions du fil (AP-15) : lue une fois, sans retenir le démarrage.
    if (useAgentPreferences.getState().status === "idle") void useAgentPreferences.getState().load();
    // Les fils des agents suivent leur fiche dès qu’elle est relue, page Agent ouverte ou non (AP-135).
    if (!isSecondaryWindow()) {
      const follow = () => {
        for (const card of rosterStore.useStore.getState().data?.agents ?? [])
          if (!card.builtIn)
            void get()
              .followCard(card.id)
              .catch(() => undefined);
      };
      rosterStore.useStore.subscribe((state, previous) => {
        if (state.updatedAt !== previous.updatedAt) follow();
      });
      follow();
    }
    coreEvents.rosterChanged((payload) => {
      const { agent, harness } = (payload ?? {}) as { agent?: string; harness?: boolean };
      if (agent && harness) noteCardChange(agent);
      // La liste est relue même sans écran qui la montre : le fil de l’agent suit sa fiche (AP-135).
      if (!isSecondaryWindow()) rosterStore.outdate();
    });
    // `fresh_start` (AP-15) : l’agent veut une session neuve ; seule la fenêtre qui fait tourner sa session la note.
    coreEvents.agentFreshStart((payload) => {
      const { conversation, reason, summarized } = payload as {
        conversation: string;
        reason: string;
        summarized?: boolean;
      };
      if (!sessions.has(conversation) || !current(conversation)?.thread) return;
      patchConversation(conversation, (latest) => ({
        ...latest,
        freshStart: { reason, at: Date.now(), ...(summarized ? { summarized: true } : {}) },
      }));
    });
    // Seule la fenêtre principale relance les suivis et lance les délégués : deux fenêtres relanceraient deux fois. Une
    // fenêtre secondaire est un miroir (`agentsWindow.ts`), et ne passe pas ici.
    if (!isSecondaryWindow()) {
      // Résultats que les agents passent à Alfred : il les connaît même si son fil n’a jamais été ouvert (AP-56).
      tracesStore.retain();
      // Délégation : les tâches prêtes des coordinatrices partent dans leurs propres conversations.
      void import("./delegation").then(({ bindDelegation }) => bindDelegation(agents));
      // Entre agents (AP-8) : les questions et informations partent dans la conversation de l’agent visé.
      void import("./lateral").then(({ bindLateral }) => bindLateral(agents));
    }
    watchConversationTitles(
      {
        candidates: () =>
          Object.values(get().loaded)
            .filter((conversation) => conversation.autoTitle && !isAgentConversation(conversation))
            .map((conversation) => ({ id: conversation.id, firstMessage: conversation.turns[0]?.user.text })),
        stillWanted: (id) => Boolean(current(id)?.autoTitle),
        setTitle: async (id, title) => {
          const next = cleanConversationTitle(title);
          if (!next) return;
          patchConversation(id, (conversation) => ({ ...conversation, title: next, autoTitle: undefined }));
          await save(id);
        },
        model: () => titlingModel(get().defaults, get().titling),
        subscribe: agents.subscribe,
      },
      async (prompt, model, timeoutMs) => (await import("./oneShot")).complete(prompt, model, timeoutMs),
    );
    void bindMainWindowClose({ save: () => get().flush(), stopSessions: closeAllSessions }).catch(() => undefined);
  };

  /** Un tour, une question, un message en attente ou un travail de fond : le fil ne se range pas maintenant (AP-122). */
  const isBusy = (thread: ConversationHeader): boolean => {
    const { headers, runtime } = get();
    const works = (id: string) => {
      const state = runtime[id];
      return (
        state !== undefined &&
        (state.status !== "idle" || state.approvals.length + state.queued.length > 0 || hasRunningWork(state))
      );
    };
    return (
      Boolean(thread.pendingQuestion) ||
      current(thread.id)?.turns.at(-1)?.status === "running" ||
      works(thread.id) ||
      backgroundWorkOf(headers, thread.agent ?? ALFRED_AGENT).some(({ id }) => works(id))
    );
  };

  /** Retire de la mémoire les échanges rangés d’un fil que personne ne regarde, ici ou ailleurs : l’écran ne bouge pas. */
  const dropMoved = (id: string) => {
    if (!movedTurns.has(id) || !get().loaded[id] || mirrors > 0 || isViewed(id)) return;
    flushStream();
    const conversation = current(id);
    if (conversation) commit([withoutMoved(conversation)]);
    movedTurns.delete(id);
  };

  /**
   * Range les vieux échanges des fils dans leurs archives (AP-122), en arrière-plan : le cœur choisit et écrit, d’un
   * seul coup. Un fil occupé attend le passage suivant ; un service lent ou en panne ne change rien à l’écran.
   */
  const tidyThreads = async () => {
    const space = currentSpace();
    if (!get().ready || get().loadError) return;
    for (const id of [...movedTurns.keys()]) dropMoved(id);
    const threads = get().headers.filter((header) => header.thread && !header.archived);
    // Le cœur découpe ce qui est enregistré : une écriture en attente part d’abord.
    await Promise.all(threads.filter(({ id }) => saveTimers.has(id)).map(({ id }) => save(id)));
    const answer = await core.conversationsTidy<{ moved?: ArchivedPart[] } | null>({
      busy: threads.filter(isBusy).map(({ id }) => id),
    });
    if (currentSpace() !== space) return;
    for (const { id, turns, archivedUntil, archives } of answer?.moved ?? []) {
      movedTurns.set(id, new Set([...(movedTurns.get(id) ?? []), ...turns]));
      const added = validateHeaders(archives);
      const ids = new Set(added.map((header) => header.id));
      set((state) => ({ headers: [...state.headers.filter((header) => !ids.has(header.id)), ...added] }));
      // Réenregistré ensuite : un message arrivé pendant le rangement a pu écrire le fil d’avant.
      if (current(id)) patchConversation(id, (conversation) => ({ ...conversation, archivedUntil }));
      else
        set((state) => ({
          headers: state.headers.map((header) => (header.id === id ? { ...header, archivedUntil } : header)),
        }));
      dropMoved(id);
    }
  };

  /** L’espace change : ce qui attendait d’être rangé est oublié. */
  const forgetSpace = () => {
    movedTurns.clear();
    nextTidy = 0;
  };

  return { startBackground, dropMoved, tidyThreads, forgetSpace };
}
