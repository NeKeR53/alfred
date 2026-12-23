/**
 * L’agent de la conversation ouverte, et ce que son suivi et sa fiche lisent tous les deux : son fil, ce que seul le cœur
 * connaît (`agentPanelData.ts`), ses questions en attente, les activités en cours. Un fragment reçu pendant une réponse
 * ne redessine ni l’un ni l’autre.
 */
import { useEffect, useRef, useState } from "react";
import { useStore } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { onNativeEvent } from "../../../lib/native";
import { useRetain } from "../../../shell/domainStore";
import { isCreator, useShell } from "../../../shell/store";
import { type ActivitiesView, asView, NO_ACTIVITIES } from "../../pill/activities";
import { WORKER_AGENT } from "../../pill/team";
import { pillWaitingStore, threadTarget } from "../../pill/waiting";
import {
  ALFRED_AGENT,
  agentOfConversation,
  builtInAgents,
  knownAgents,
  type RosterAgent,
  rosterStore,
  workingAgents,
} from "../../roster/store";
import { workAgent } from "../backgroundWork";
import { useAgents } from "../store";
import { type AgentPanelData, agentPanelStore } from "./agentPanelData";

export function useOpenAgent() {
  const headers = useAgents((state) => state.headers);
  const activeId = useAgents((state) => state.activeId);
  const creator = useShell((state) => isCreator(state));
  const roster = rosterStore.useStore((state) => state.data);
  useRetain(rosterStore);
  const agents = knownAgents(roster);
  const working = workingAgents(agents, creator);
  // Le sien, son fil ou un échange de son historique ; Alfred sans conversation ouverte.
  const named = useAgents((state) => (state.activeId ? state.loaded[state.activeId]?.agent : undefined));
  const agent = named ?? headers.find((header) => header.id === activeId)?.agent;
  const agentId = agentOfConversation(agent ? { agent } : {}, working);
  const card = agents.find((known) => known.id === agentId) ?? (builtInAgents()[0] as RosterAgent);
  const thread = headers.find(
    (header) => header.thread && !header.archived && (header.agent ?? ALFRED_AGENT) === agentId,
  );
  /** Agent qui mène une conversation, workers compris ; `undefined` si elle n’est pas connue ici. */
  const ownerOf = (id: string) => {
    const header = headers.find((candidate) => candidate.id === id);
    return header ? workAgent(headers, header) : undefined;
  };
  return { agents, card, thread, activeId: activeId ?? undefined, headers, ownerOf };
}

export type OpenAgent = ReturnType<typeof useOpenAgent>;

/** Travail de l’agent lui-même (`pill.work`). Un worker sans agent est à Alfred ; une mission, à qui la mène (AP-115). */
export const isOwnWorker = (agent: string, worker: string) =>
  worker === agent || (agent === ALFRED_AGENT && worker === WORKER_AGENT);

/** Ce que seul le cœur connaît de l’agent, relu à la fin d’un tour de son fil sans vider l’écran. */
export function useAgentPanel(agent: string, threadId: string | undefined) {
  // Le fil se charge s’il ne l’est pas (on regarde un ancien échange) : la session vient de lui.
  useEffect(() => {
    if (threadId && !useAgents.getState().loaded[threadId]) void useAgents.getState().ensureLoaded(threadId);
  }, [threadId]);
  const store = agentPanelStore(agent);
  useRetain(store);
  const data = useStore(store.useStore, (state) => state.data);
  const error = useStore(store.useStore, (state) => state.error);
  const ended = useAgents((state) =>
    threadId ? state.loaded[threadId]?.turns.filter((turn) => turn.endedAt !== undefined).length : undefined,
  );
  const seen = useRef<{ threadId: string | undefined; ended: number } | undefined>(undefined);
  useEffect(() => {
    if (ended === undefined) return;
    const before = seen.current;
    seen.current = { threadId, ended };
    if (before && before.threadId === threadId && before.ended !== ended) void store.refresh();
  }, [ended, threadId, store]);
  return { data, error, retry: () => void store.refresh() };
}

/** Questions qui attendent l’utilisateur dans la pastille, avec l’agent qui les pose. */
export function useWaitingQuestions({ ownerOf }: Pick<OpenAgent, "ownerOf">) {
  useRetain(pillWaitingStore);
  const waiting = pillWaitingStore.useStore(useShallow((state) => state.data ?? []));
  return waiting.map((question) => ({
    ...question,
    agent: threadTarget(question.conversation) ?? ownerOf(question.conversation),
  }));
}

/** Activités et tâches en cours de tous les agents : lues avec le panneau, puis suivies par leur événement. */
export function useRunningWork(data: AgentPanelData | undefined): ActivitiesView {
  const [live, setLive] = useState<ActivitiesView | undefined>(undefined);
  useEffect(
    () =>
      onNativeEvent("pill:activities", (payload) => {
        const view = asView(payload);
        if (view) setLive(view);
      }),
    [],
  );
  return live ?? asView(data?.activities) ?? NO_ACTIVITIES;
}
