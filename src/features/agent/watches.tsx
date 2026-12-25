/**
 * Suivis : une conversation qui attend un événement de module (fin d’une CI, d’une automatisation) est relancée
 * quand il arrive, ou à l’échéance. Rust garde les suivis dans la base de l’espace et les déclenche
 * (`src-tauri/src/agents/watches.rs`) ; la coquille dépose le message dans la conversation, une seule fois, puis le
 * marque livré. Une ligne au-dessus de la saisie montre ce que la conversation attend, avec sa croix.
 */
import { useEffect, useState } from "react";
import { Alert } from "socle-ui";
import { useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { Stack } from "../../kit";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { WATCH_TURN } from "./model";
import { useAgents } from "./store";

export interface AgentWatch {
  id: string;
  conversation: string;
  event: string;
  label: string;
  deadline: number;
  status: "waiting" | "fired";
  reason?: "event" | "timeout" | null;
  message?: string;
}

let bound = false;
let delivering: Promise<void> | undefined;
/** Un suivi s’est déclenché depuis la dernière lecture : la liste est à relire. */
let again = false;

/** Relance les conversations dont un suivi s’est déclenché, chacune une fois (`watch:<id>`). */
function deliverWatches(): Promise<void> {
  again = true;
  delivering ??= (async () => {
    try {
      while (again) {
        again = false;
        await deliverFired();
      }
    } finally {
      delivering = undefined;
    }
  })();
  return delivering;
}

async function deliverFired() {
  const pending = await invoke<AgentWatch[] | null>("agents.watches.pending");
  for (const watch of pending ?? []) {
    await useAgents.getState().ensureLoaded(watch.conversation);
    const conversation = useAgents.getState().loaded[watch.conversation];
    if (!conversation || conversation.archived) {
      await invoke("agents.watches.cancelConversation", { conversation: watch.conversation });
      continue;
    }
    await useAgents
      .getState()
      .send(
        watch.conversation,
        { text: watch.message ?? "", attachments: [], contexts: [] },
        { messageId: `${WATCH_TURN}${watch.id}` },
      );
    await invoke("agents.watches.delivered", { id: watch.id });
  }
}

/** À appeler une fois, quand les conversations sont chargées : relance ce qui s’est déclenché, puis écoute. */
export function bindAgentWatches() {
  if (bound) return;
  bound = true;
  onNativeEvent("agent:watches", (payload) => {
    if ((payload as { fired?: boolean } | null)?.fired) void deliverWatches().catch(() => undefined);
  });
  onCoreCatchUp(deliverWatches);
  void deliverWatches().catch(() => undefined);
}

export function useWatches(conversationId: string): AgentWatch[] {
  const [watches, setWatches] = useState<AgentWatch[]>([]);
  useEffect(() => {
    let alive = true;
    const load = () =>
      void invoke<AgentWatch[] | null>("agents.watches.list", { conversation: conversationId })
        .then((list) => alive && setWatches((list ?? []).filter((watch) => watch.status === "waiting")))
        .catch(() => undefined);
    load();
    const stop = onNativeEvent("agent:watches", load);
    const stopCatchUp = onCoreCatchUp(load);
    return () => {
      alive = false;
      stop();
      stopCatchUp();
    };
  }, [conversationId]);
  return watches;
}

const time = (ms: number) =>
  new Date(ms).toLocaleString(intlLocale(), { weekday: "short", hour: "2-digit", minute: "2-digit" });

/** « Relance à la fin de … · au plus tard … », au-dessus de la saisie : un `Alert` par relance, qu’on peut annuler. */
export function WatchLines({ watches }: { watches: AgentWatch[] }) {
  const t = useT();
  return (
    <Stack gap="sm">
      {watches.map((watch) => (
        <Alert
          key={watch.id}
          action={{
            label: t.agent.watches.cancel,
            onPress: () => void invoke("agents.watches.cancel", { id: watch.id }).catch(() => undefined),
          }}
        >
          {t.agent.watches.line(watch.label, time(watch.deadline))}
        </Alert>
      ))}
    </Stack>
  );
}
