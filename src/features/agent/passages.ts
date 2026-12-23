/**
 * Passages d’automatisation en cours dont un agent est responsable et que son fil ne montre pas déjà comme une
 * conversation (AP-66) : des étapes qui appellent des fonctions, ou l’agent d’une page. Le fil s’affiche sans les
 * attendre ; la liste est celle des automatisations, déjà partagée.
 */
import { useEffect } from "react";
import { useShallow } from "zustand/react/shallow";
import type { AutomationItem } from "../automations/api";
import { automationsStore } from "../automations/store";
import { ALFRED_AGENT } from "../roster/ids";
import type { ConversationHeader } from "./model";

export interface RunningPassage {
  id: string;
  name: string;
  /** « planning », « exécution manuelle » : ce qui l’a lancé. */
  trigger?: string;
  startedAt: number;
}

const NO_PASSAGES: RunningPassage[] = [];

type Item = Pick<
  AutomationItem,
  "id" | "name" | "running" | "owner" | "lastRunAt" | "lastTrigger" | "lastConversation"
>;

export function passagesOf(
  items: readonly Item[],
  /** Agent responsable ; `undefined` : tous (le suivi choisit déjà ses automatisations). */
  agent: string | undefined,
  work: readonly Pick<ConversationHeader, "id" | "lastStatus">[],
  /** Conversation qui travaille déjà sous les yeux de l’utilisateur. */
  busy?: string,
): RunningPassage[] {
  const shown = new Set(work.filter((header) => header.lastStatus === "running").map((header) => header.id));
  if (busy) shown.add(busy);
  return items
    .filter((item) => item.running && (agent === undefined || (item.owner ?? ALFRED_AGENT) === agent))
    .filter((item) => !item.lastConversation || !shown.has(item.lastConversation))
    .map((item) => ({
      id: item.id,
      name: item.name,
      ...(item.lastTrigger ? { trigger: item.lastTrigger } : {}),
      startedAt: item.lastRunAt ? Date.parse(item.lastRunAt) : Date.now(),
    }));
}

/** Rien n’est lu hors du fil d’un agent (`agent` absent). */
export function useRunningPassages(
  agent: string | undefined,
  work: readonly ConversationHeader[],
  busy?: string,
): RunningPassage[] {
  useEffect(() => (agent ? automationsStore.retain() : undefined), [agent]);
  // Seuls les passages en cours : la liste qui arrive, ou un réglage changé ailleurs, ne redessine pas le fil.
  const items = automationsStore.useStore(
    useShallow((state) => state.data?.automations.filter((item) => item.running) ?? []),
  );
  return agent && items.length ? passagesOf(items, agent, work, busy) : NO_PASSAGES;
}
