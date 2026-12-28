/**
 * Suivis : une conversation qui attend un événement de module (fin d’une CI, d’une automatisation) est relancée
 * quand il arrive, ou à l’échéance. Rust garde les suivis dans la base de l’espace et les déclenche
 * (`src-tauri/src/agents/watches.rs`) ; la coquille dépose le message dans la conversation, une seule fois, puis le
 * marque livré. Ce que la conversation attend se lit dans le panneau de droite (`panel/AgentActivity.tsx`), jamais dans la
 * conversation ni au-dessus de la saisie (demande d’Alexandre, 2026-12-28).
 *
 * Un suivi « perdu » (AP-151) est une commande de fond morte avec sa session : le message, écrit ici dans la langue de
 * l’utilisateur, donne les commandes et leur cause d’arrêt, et laisse l’agent juger.
 */
import { useEffect, useState } from "react";
import { Button, Modal } from "socle-ui";
import { messages, useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import { requestTurn, WATCH_TURN } from "./model";
import { useAgents } from "./store";

export interface AgentWatch {
  id: string;
  conversation: string;
  event: string;
  label: string;
  deadline: number;
  status: "waiting" | "fired";
  reason?: "event" | "timeout" | "lost" | null;
  message?: string;
  /** Commandes d’un suivi perdu, avec la cause de leur arrêt. */
  commands?: { title: string; command?: string; cause: "closed" | "exited" | "restarted" }[];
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

function lostMessage(commands: NonNullable<AgentWatch["commands"]>) {
  const t = messages().agent.watches;
  const lines = commands.map(({ title, command, cause }) => {
    const run = command && command !== title ? ` : \`${command}\`` : "";
    return `- ${title}${run} (${t.cause[cause]})`;
  });
  return t.lost(lines.join("\n"));
}

const failed = (title: string, error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error", dedupeKey: `watches:${title}` });

/** La relance du suivi, dans sa conversation. `false` : elle attend encore. */
async function deliver(watch: AgentWatch) {
  await useAgents.getState().ensureLoaded(watch.conversation);
  const { loaded, headers } = useAgents.getState();
  const conversation = loaded[watch.conversation];
  // Connue mais illisible pour le moment : le suivi attend, il n’est pas perdu.
  if (!conversation && headers?.some((header) => header.id === watch.conversation && !header.archived)) return false;
  if (!conversation || conversation.archived) {
    await invoke("agents.watches.cancelConversation", { conversation: watch.conversation });
    return true;
  }
  // Un suivi perdu prolonge la demande : dite à la voix, sa suite se dit.
  const spoken = watch.commands ? requestTurn(conversation.turns ?? [])?.user.spoken : false;
  await useAgents.getState().send(
    watch.conversation,
    {
      text: watch.commands ? lostMessage(watch.commands) : (watch.message ?? ""),
      attachments: [],
      contexts: [],
      ...(spoken ? { spoken: true } : {}),
    },
    { messageId: `${WATCH_TURN}${watch.id}` },
  );
  return true;
}

async function deliverFired() {
  const pending = await invoke<AgentWatch[] | null>("agents.watches.pending").catch((error: unknown) => {
    failed(messages().agent.watches.unread, error);
    return null;
  });
  // Un envoi refusé n’arrête pas les autres : le suivi reste à livrer, et cela se dit.
  for (const watch of pending ?? []) {
    try {
      if (await deliver(watch)) await invoke("agents.watches.delivered", { id: watch.id });
    } catch (error) {
      failed(messages().agent.watches.unsent, error);
    }
  }
}

/**
 * Appelée quand les conversations d’un espace sont chargées : relance ce qui s’est déclenché ou perdu. La première fois,
 * écoute aussi la suite.
 */
export function bindAgentWatches() {
  if (!bound) {
    bound = true;
    onNativeEvent("agent:watches", (payload) => {
      if ((payload as { fired?: boolean } | null)?.fired) void deliverWatches().catch(() => undefined);
    });
    onCoreCatchUp(deliverWatches);
  }
  void deliverWatches().catch(() => undefined);
}

/** Suivis en attente d’une conversation, avec la panne de leur lecture. La dernière liste connue reste affichée. */
export function useWatches(conversationId: string | undefined) {
  const [read, setRead] = useState<{ conversation?: string; watches: AgentWatch[]; error?: string }>({ watches: [] });
  const [attempt, setAttempt] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `attempt` relance la lecture (« Réessayer »).
  useEffect(() => {
    if (!conversationId) return;
    let alive = true;
    const load = () =>
      void invoke<AgentWatch[] | null>("agents.watches.list", { conversation: conversationId })
        .then((list) => {
          if (!alive) return;
          const watches = (list ?? []).filter((watch) => watch.status === "waiting");
          setRead({ conversation: conversationId, watches });
        })
        .catch((error: unknown) => {
          if (!alive) return;
          const reason = errorMessage(error);
          setRead((known) => ({
            conversation: conversationId,
            watches: known.conversation === conversationId ? known.watches : [],
            error: reason,
          }));
        });
    load();
    const stop = onNativeEvent("agent:watches", load);
    const stopCatchUp = onCoreCatchUp(load);
    return () => {
      alive = false;
      stop();
      stopCatchUp();
    };
  }, [conversationId, attempt]);
  // Une autre conversation vient de s’ouvrir : ses suivis ne sont pas encore lus.
  const own = read.conversation === conversationId ? read : undefined;
  return { watches: own?.watches ?? [], error: own?.error, retry: () => setAttempt((count) => count + 1) };
}

const time = (ms: number) =>
  new Date(ms).toLocaleString(intlLocale(), { weekday: "short", hour: "2-digit", minute: "2-digit" });

/** Une relance prévue, ouverte depuis le panneau de droite : ce qu’elle attend, jusqu’à quand, et de quoi l’annuler. */
export function WatchModal({ watch, onClose }: { watch: AgentWatch; onClose: () => void }) {
  const t = useT();
  const cancel = () =>
    void invoke("agents.watches.cancel", { id: watch.id })
      .then(onClose)
      .catch((error: unknown) => failed(t.agent.watches.notCancelled, error));
  return (
    <Modal
      isOpen
      size="sm"
      title={t.agent.watches.title(watch.label)}
      description={t.agent.watches.latest(time(watch.deadline))}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose}>{t.common.close}</Button>
          <Button variant="danger" onPress={cancel}>
            {t.agent.watches.cancel}
          </Button>
        </>
      }
    />
  );
}
