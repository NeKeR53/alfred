/** Annonces des changements d’une conversation : tout de suite, ou regroupées pendant un flux. */

import type { StoreApi } from "zustand";
import { idleRuntime, withoutTurns } from "./conversationLoading";
import { tables } from "./conversationTables";
import type { Conversation, ConversationRuntime, Turn } from "./model";
import type { AgentState } from "./storeTypes";
import { finishedPart, sameDisplay } from "./streamText";
import { addToCourse, type CourseItem } from "./taskCourse";

const { lastEventAt, pendingStream, shownAt } = tables;

/** Annonces regroupées pendant une réponse : au plus une mise à jour toutes les 120 ms (8 rendus par seconde). */
const STREAM_INTERVAL_MS = 120;

/**
 * Écriture dans le fil et dans l’état vivant d’une conversation. `scheduleSave` : l’enregistrement qui suit chaque
 * changement.
 */
export function createThreadWriting({
  get,
  set,
  scheduleSave,
}: {
  get: () => AgentState;
  set: StoreApi<AgentState>["setState"];
  scheduleSave: (id: string) => void;
}) {
  /*
   * Annonces regroupées, reprises de OneApp : un changement isolé est annoncé tout de suite ; pendant un flux
   * (fragments de réponse, activités), les suivants attendent au plus 120 ms. Sans cela, chaque fragment recopie le
   * relevé et redessine la page, et la saisie de l’utilisateur ralentit dès qu’un agent travaille.
   */
  let streamTimer: ReturnType<typeof setTimeout> | undefined;

  /** État le plus récent d’une conversation, annonces retenues comprises. */
  const current = (id: string): Conversation | undefined => pendingStream.get(id) ?? get().loaded[id];

  const commit = (conversations: Conversation[]) => {
    if (!conversations.length) return;
    const byId = new Map(conversations.map((conversation) => [conversation.id, conversation]));
    set((state) => ({
      loaded: { ...state.loaded, ...Object.fromEntries(byId) },
      headers: state.headers.map((header) => {
        const next = byId.get(header.id);
        return next ? withoutTurns(next) : header;
      }),
    }));
  };

  const flushStream = () => {
    if (!pendingStream.size) return;
    const pending = [...pendingStream.values()];
    pendingStream.clear();
    commit(pending);
  };

  /** Déroulés reçus pas encore affichés, dans l’ordre : un texte qui arrive par morceaux se montre par lots. */
  const courseParts: { id: string; taskId: string; item: CourseItem; append: boolean }[] = [];

  const flushCourses = () => {
    const parts = courseParts.splice(0);
    for (const id of new Set(parts.map((part) => part.id)))
      patchRuntime(id, (runtime) => {
        const courses = { ...runtime.courses };
        for (const part of parts)
          if (part.id === id) courses[part.taskId] = addToCourse(courses[part.taskId], part.item, part.append);
        return { ...runtime, courses };
      });
  };

  const armStream = () => {
    streamTimer = setTimeout(settleStream, STREAM_INTERVAL_MS);
  };

  const addCourse = (id: string, taskId: string, item: CourseItem, append = false) => {
    courseParts.push({ id, taskId, item, append });
    // Un morceau de texte attend le prochain lot du flux ; tout le reste se montre tout de suite.
    if (append && !streamTimer) armStream();
    if (!append) flushCourses();
  };

  const settleStream = () => {
    streamTimer = undefined;
    flushCourses();
    if (!pendingStream.size) return;
    const now = Date.now();
    const changed: Conversation[] = [];
    for (const [id, next] of pendingStream) {
      const shown = get().loaded[id];
      // Une phrase pas encore finie attend ici ; `current` la garde, et la suite du flux la complète.
      const part = finishedPart(next, shown, now - (shownAt.get(id) ?? now), now - (lastEventAt.get(id) ?? 0));
      if (part === next) pendingStream.delete(id);
      if (sameDisplay(shown, part)) continue;
      shownAt.set(id, now);
      changed.push(part);
    }
    commit(changed);
    armStream();
  };

  const patchConversation = (
    id: string,
    change: (conversation: Conversation) => Conversation,
    options: { stream?: boolean } = {},
  ) => {
    const base = current(id);
    if (!base) return;
    const changed = change(base);
    const next = { ...changed, lastStatus: changed.turns.at(-1)?.status };
    if (options.stream && streamTimer) pendingStream.set(id, next);
    else {
      pendingStream.delete(id);
      flushStream();
      commit([next]);
      if (options.stream) armStream();
    }
    scheduleSave(id);
  };

  const patchTurn = (id: string, change: (turn: Turn) => Turn, options: { stream?: boolean } = {}) =>
    patchConversation(
      id,
      (conversation) => {
        const turns = [...conversation.turns];
        const last = turns.at(-1);
        if (!last) return conversation;
        turns[turns.length - 1] = change(last);
        return { ...conversation, turns };
      },
      options,
    );

  const patchRuntime = (id: string, change: (runtime: ConversationRuntime) => ConversationRuntime) =>
    set((state) => ({ runtime: { ...state.runtime, [id]: change(state.runtime[id] ?? idleRuntime) } }));

  /** Les annonces retenues sont oubliées avec leur minuterie. */
  const stopStream = () => {
    clearTimeout(streamTimer);
    streamTimer = undefined;
  };

  return {
    current,
    commit,
    flushStream,
    stopStream,
    addCourse,
    flushCourses,
    patchConversation,
    patchTurn,
    patchRuntime,
  };
}
