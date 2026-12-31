/**
 * Suivis : une conversation qui attend un événement de module (fin d’une CI, d’une automatisation) est relancée
 * quand il arrive, ou à l’échéance. Rust garde les suivis dans la base de l’espace et les déclenche
 * (`src-tauri/src/agents/watches.rs`) ; la coquille dépose le message dans la conversation, une seule fois, puis le
 * marque livré.
 *
 * Un suivi « perdu » (AP-151) est une commande de fond morte avec sa session : le message, écrit ici dans la langue de
 * l’utilisateur, donne les commandes et leur cause d’arrêt, et laisse l’agent juger.
 */

import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import { core, coreEvents } from "./core";
import { requestTurn, WATCH_TURN } from "./model";
import type { AgentStore } from "./storeTypes";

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
function deliverWatches(agents: AgentStore): Promise<void> {
  again = true;
  delivering ??= (async () => {
    try {
      while (again) {
        again = false;
        await deliverFired(agents);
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

export const failed = (title: string, error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error", dedupeKey: `watches:${title}` });

/** La relance du suivi, dans sa conversation. `false` : elle attend encore. */
async function deliver(agents: AgentStore, watch: AgentWatch) {
  await agents.getState().ensureLoaded(watch.conversation);
  const { loaded, headers } = agents.getState();
  const conversation = loaded[watch.conversation];
  // Connue mais illisible pour le moment : le suivi attend, il n’est pas perdu.
  if (!conversation && headers?.some((header) => header.id === watch.conversation && !header.archived)) return false;
  if (!conversation || conversation.archived) {
    await core.agentsWatchesCancelConversation({ conversation: watch.conversation });
    return true;
  }
  // Un suivi perdu prolonge la demande : dite à la voix, sa suite se dit.
  const spoken = watch.commands ? requestTurn(conversation.turns ?? [])?.user.spoken : false;
  await agents.getState().send(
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

async function deliverFired(agents: AgentStore) {
  const pending = await core.agentsWatchesPending<AgentWatch[] | null>().catch((error: unknown) => {
    failed(messages().agent.watches.unread, error);
    return null;
  });
  // Un envoi refusé n’arrête pas les autres : le suivi reste à livrer, et cela se dit.
  for (const watch of pending ?? []) {
    try {
      if (await deliver(agents, watch)) await core.agentsWatchesDelivered({ id: watch.id });
    } catch (error) {
      failed(messages().agent.watches.unsent, error);
    }
  }
}

/**
 * Appelée quand les conversations d’un espace sont chargées : relance ce qui s’est déclenché ou perdu. La première fois,
 * écoute aussi la suite.
 */
export function bindAgentWatches(agents: AgentStore) {
  if (!bound) {
    bound = true;
    coreEvents.agentWatches((payload) => {
      if ((payload as { fired?: boolean } | null)?.fired) void deliverWatches(agents).catch(() => undefined);
    });
    onCoreCatchUp(() => deliverWatches(agents));
  }
  void deliverWatches(agents).catch(() => undefined);
}
