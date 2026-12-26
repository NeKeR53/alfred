/**
 * Travail de sous-agent ouvert au centre, à la place du fil de sa conversation (AP-142). La page de conversation
 * montée le montre ; ouvert d’ailleurs (suivi d’un agent, autre page), Alfred affiche d’abord cette conversation.
 */
import { useEffect, useRef } from "react";
import { create } from "zustand";
import { useComposerDrafts } from "./drafts";
import type { AgentTask } from "./harness";
import type { PastedContext } from "./model";
import { useAgents } from "./store";

export interface OpenedWork {
  conversation: string;
  taskId: string;
}

export const useWorkView = create<{ opened?: OpenedWork }>(() => ({}));

/** Pages de conversation montées : nombre par conversation. */
const hosts = new Map<string, number>();

export function hostWork(conversation: string): () => void {
  hosts.set(conversation, (hosts.get(conversation) ?? 0) + 1);
  return () => {
    hosts.set(conversation, (hosts.get(conversation) ?? 1) - 1);
  };
}

/** Changer de conversation ferme la vue ; une réponse ou un autre rafraîchissement la laisse. */
let watching = false;
function watchConversation() {
  if (watching) return;
  watching = true;
  useAgents.subscribe((state, before) => {
    const { opened } = useWorkView.getState();
    if (opened && state.activeId !== before.activeId && state.activeId !== opened.conversation) closeWork();
  });
}

export function openWork(conversation: string, taskId: string) {
  watchConversation();
  useWorkView.setState({ opened: { conversation, taskId } });
  if (!hosts.get(conversation)) void useAgents.getState().show(conversation);
}

export function closeWork() {
  if (useWorkView.getState().opened) useWorkView.setState({ opened: undefined });
}

/** Brouillon de la saisie d’un travail : celui du fil est gardé à part. */
export const workDraftKey = (conversation: string, taskId: string) => `travail:${conversation}:${taskId}`;

const STATES: Record<AgentTask["status"], string> = {
  running: "en cours",
  completed: "terminé",
  failed: "en échec",
  stopped: "arrêté",
};

/** Ce que l’agent de la conversation apprend d’un message écrit depuis un travail ; il ne se montre pas. */
export function workContext(task: AgentTask): PastedContext {
  return {
    id: `travail-${crypto.randomUUID()}`,
    title: "Travail d’arrière-plan",
    text: `Titre : ${task.title}\nIdentifiant : ${task.taskId}\nÉtat : ${STATES[task.status]}\nL’utilisateur écrit à propos de ce travail. S’il change ce qui est en cours, transmets-lui ses mots par l’outil de ton harnais qui écrit à un sous-agent, s’il en a un. Sinon, traite la demande toi-même et dis-le.`,
    hidden: true,
  };
}

/** Échap ramène au fil, sauf si la saisie a du texte ou si autre chose est ouvert par-dessus. */
function useEscapeToThread(draftKey: string | undefined) {
  useEffect(() => {
    if (!draftKey) return;
    const back = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      if (useComposerDrafts.getState().drafts[draftKey]?.text.trim()) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]')) return;
      event.preventDefault();
      event.stopPropagation();
      closeWork();
    };
    // Avant la saisie, dont Échap arrêterait sinon la réponse.
    window.addEventListener("keydown", back, true);
    return () => window.removeEventListener("keydown", back, true);
  }, [draftKey]);
}

/** Travail que cette page de conversation montre au centre, s’il y en a un. */
export function useShownWork(conversation: string | undefined, shown: boolean): AgentTask | undefined {
  const opened = useWorkView((state) => state.opened);
  const taskId = shown && opened && opened.conversation === conversation ? opened.taskId : undefined;
  const task = useAgents((state) =>
    conversation && taskId ? state.runtime[conversation]?.tasks?.[taskId] : undefined,
  );
  const host = shown ? conversation : undefined;
  useEffect(() => (host ? hostWork(host) : undefined), [host]);
  // La page passe à une autre conversation : la vue se ferme.
  const last = useRef(conversation);
  useEffect(() => {
    if (conversation === last.current) return;
    last.current = conversation;
    const now = useWorkView.getState().opened;
    if (conversation && now && now.conversation !== conversation) closeWork();
  }, [conversation]);
  useEscapeToThread(conversation && task ? workDraftKey(conversation, task.taskId) : undefined);
  return task;
}
