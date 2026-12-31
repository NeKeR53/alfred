/**
 * Messages entre agents (AP-8) : une question ou une information d’un agent à un autre, gardée par le cœur sous un
 * plafond par paire (`agent_roster.rs`, `ask_agent`, `tell_agent`). La coquille les dépose comme des messages :
 *
 * - la réponse à une question, dans la conversation qui l’a posée (encore ouverte), sinon dans le fil de l’agent ;
 * - une question ou une information, dans le fil de l’agent visé (AP-15). Les anciennes conversations « Échanges
 *   avec … » restent dans l’historique de l’agent.
 *
 * Le message attend son tour si la conversation travaille (file de la conversation). Seule la fenêtre principale
 * dépose : deux fenêtres déposeraient deux fois.
 *
 * Un message reste en attente dans le cœur jusqu’à sa confirmation, donnée une fois écrit dans la conversation : un
 * dépôt refusé, ou Alfred fermé entre-temps, le fait repartir. Déjà présent dans une conversation, il est seulement
 * confirmé. La file d’une conversation est bornée : pleine, le message attend dans le cœur, et repart quand une place
 * se libère.
 */

import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ALFRED_AGENT, core, coreEvents } from "../roster/api";
import type { Provider } from "./harness";
import { LATERAL_TURN, MAX_QUEUED_MESSAGES } from "./model";
import type { AgentStore } from "./storeTypes";
import { ensureThreadIn } from "./threadSearch";

export interface LateralMessage {
  id: string;
  /** Agent qui reçoit, et son nom. */
  agent: string;
  agentName: string;
  /** Agent qui écrit, et son nom. */
  peer: string;
  peerName: string;
  /** Conversation où déposer : celle de la question pour une réponse ; absente, le fil de l’agent. */
  conversation: string | null;
  reply: boolean;
  text: string;
  /** Harnais de l’agent visé, pour son fil s’il faut le créer. */
  provider?: Provider | null;
  model?: string | null;
  effort?: string | null;
}

/** Conversation encore ouverte (chargée, non archivée) ; sinon `undefined`. */
async function usable(agents: AgentStore, id: string | null): Promise<string | undefined> {
  if (!id) return undefined;
  // Une conversation illisible fait échouer le dépôt (notifié) : elle n’est pas prise pour une conversation retirée.
  await agents.getState().ensureLoaded(id);
  const conversation = agents.getState().loaded[id];
  return conversation && !conversation.archived ? id : undefined;
}

const queueFull = (agents: AgentStore, id: string) =>
  (agents.getState().runtime[id]?.queued.length ?? 0) >= MAX_QUEUED_MESSAGES;

/** La file de la conversation visée est pleine : le message attend, ce n’est pas une panne. */
class Waiting {
  constructor(readonly conversation: string) {}
}

/** La conversation a ce message, dans un tour ou dans sa file. */
async function holds(agents: AgentStore, id: string, messageId: string): Promise<boolean> {
  await agents.getState().ensureLoaded(id);
  const { loaded, runtime } = agents.getState();
  return Boolean(
    loaded[id]?.turns.some((turn) => turn.id === messageId) ||
      runtime[id]?.queued.some((item) => item.id === messageId),
  );
}

/**
 * La conversation qui a déjà reçu ce message, quand sa confirmation a manqué : celle de la question, ou un fil de
 * l’agent. La cible a pu changer depuis (conversation archivée, fil remplacé). Charger d’anciens fils coûte : pas pour
 * un message neuf.
 */
async function received(agents: AgentStore, message: LateralMessage, messageId: string): Promise<string | undefined> {
  if (!agents.getState().ready) await agents.getState().load();
  const threads = agents
    .getState()
    .headers.filter((header) => header.thread && (header.agent ?? ALFRED_AGENT) === message.agent)
    .map((header) => header.id);
  for (const id of message.conversation ? [message.conversation, ...threads] : threads)
    if (await holds(agents, id, messageId)) return id;
  return undefined;
}

/** Envoie un message : une réponse dans la conversation qui a demandé si elle est encore là, sinon le fil de l’agent. */
async function send(agents: AgentStore, message: LateralMessage, messageId: string): Promise<string> {
  let target = message.reply ? await usable(agents, message.conversation) : undefined;
  if (!target) {
    target = await ensureThreadIn(agents, message.agent, {
      name: message.agentName,
      provider: message.provider,
      model: message.model,
      effort: message.effort,
    });
    await agents.getState().ensureLoaded(target);
  }
  if (queueFull(agents, target)) throw new Waiting(target);
  await agents.getState().send(target, { text: message.text, attachments: [], contexts: [] }, { messageId });
  return target;
}

/**
 * Dépose un message et l’écrit sur le disque ; une erreur le laisse en attente dans le cœur. `missed` : sa confirmation
 * a pu manquer. Sinon sa cible suffit, et `send` y écarte le doublon.
 */
async function deliver(agents: AgentStore, message: LateralMessage, missed: boolean): Promise<void> {
  const messageId = `${LATERAL_TURN}${message.id}`;
  const earlier = missed ? await received(agents, message, messageId) : undefined;
  const target = earlier ?? (await send(agents, message, messageId));
  // `send` ne dit rien d’une conversation qui ne se charge pas : le message doit y être, et être écrit.
  if (!(await holds(agents, target, messageId)) || !(await agents.getState().persist(target))) {
    const { loadError, saveError } = agents.getState();
    throw new Error(loadError ?? saveError ?? messages().roster.notDelivered);
  }
}

/** Taille d’une lecture de la file (`agent_roster.rs`, `LATERAL_PAGE`). */
const PAGE = 50;

let running: Promise<void> | undefined;
/** Un signal est arrivé depuis la dernière lecture : la file est à relire. */
let again = false;
/** Messages essayés depuis le lancement : leur confirmation a pu manquer. */
const attempted = new Set<string>();
/** Espace dont la file a été lue en entier depuis le lancement : un message qu’elle rend ensuite est neuf. */
let readSpace: string | null | undefined;
/** Pannes déjà dites depuis le lancement : la même panne du même message ne se notifie qu’une fois. */
const reported = new Set<string>();

const notDelivered = (error: unknown) =>
  notify({ title: messages().roster.notDelivered, description: errorMessage(error), tone: "error" });

/** Conversations à la file pleine, dont on attend une place. */
const watched = new Set<string>();

/** Reprend la livraison dès que la file de `conversation` a une place, après la passe en cours. */
function resumeWhenFree(agents: AgentStore, conversation: string) {
  if (watched.has(conversation)) return;
  watched.add(conversation);
  const stop = agents.subscribe(() => {
    if (queueFull(agents, conversation)) return;
    stop();
    watched.delete(conversation);
    void (running ?? Promise.resolve()).then(() => deliverPending(agents));
  });
}

/**
 * Lit les messages en attente et les dépose, un à la fois, dans l’ordre ; un échec se notifie, jamais rejeté. Appelé
 * pendant un dépôt, la file est relue ensuite : la lecture en cours a pu précéder le nouveau message. Un message n’est
 * essayé qu’une fois par passe : raté, il repart au signal suivant ou au prochain lancement.
 */
export function deliverPending(agents: AgentStore): Promise<void> {
  again = true;
  running ??= (async () => {
    const tried = new Set<string>();
    // Agents à la file pleine : leurs messages suivants attendent aussi, pour garder l’ordre.
    const full = new Set<string>();
    let more = false;
    const space = useShell.getState().snapshot?.path ?? null;
    // Première lecture : ces messages ont pu être déposés par un lancement précédent.
    const first = space !== readSpace;
    try {
      while (again || more) {
        again = false;
        const pending = (await core.rosterLateralClaim<LateralMessage[] | null>({ skip: [...tried] })) ?? [];
        const fresh = pending.filter((message) => !tried.has(message.id));
        // Page pleine : d’autres attendent. Sans rien de neuf, on s’arrête.
        more = pending.length >= PAGE && fresh.length > 0;
        for (const message of fresh) {
          tried.add(message.id);
          if (full.has(message.agent)) continue;
          const missed = first || attempted.has(message.id);
          attempted.add(message.id);
          try {
            await deliver(agents, message, missed);
            await core.rosterLateralDelivered({ id: message.id });
          } catch (error) {
            if (error instanceof Waiting) {
              full.add(message.agent);
              resumeWhenFree(agents, error.conversation);
              continue;
            }
            const failure = `${message.id}:${errorMessage(error)}`;
            if (!reported.has(failure)) notDelivered(error);
            reported.add(failure);
          }
        }
      }
      readSpace = space;
    } catch (error) {
      // Lecture en panne : on s’arrête, le prochain signal relit.
      notDelivered(error);
    } finally {
      running = undefined;
    }
  })();
  return running;
}

/** Comme un lancement : rien n’a été lu ni essayé (tests). */
export function resetLateral() {
  attempted.clear();
  reported.clear();
  readSpace = undefined;
}

let bound = false;

export function bindLateral(agents: AgentStore) {
  if (bound) return;
  bound = true;
  coreEvents.agentLateral(() => void deliverPending(agents));
  onCoreCatchUp(() => deliverPending(agents));
  void deliverPending(agents);
}
