/**
 * Préparation d’un envoi : le tour ouvert, le texte et ses contextes, et la reprise de l’historique. Rien ici ne
 * touche à l’écran.
 */
import { ALFRED_LOCALES, alfredMessages, messages } from "../../i18n";
import { invoke } from "../../lib/native";
import { ALFRED_AGENT } from "../roster/store";
import { tracesStore } from "../roster/traces";
import { isAgentConversation } from "./agentLabel";
import { backgroundNews } from "./backgroundWork";
import { delegates, delegationLines } from "./briefing";
import { tables } from "./conversationTables";
import {
  type Conversation,
  type ConversationHeader,
  conversationTitle,
  lastAssistantText,
  MAX_INSTRUCTIONS_BYTES,
  outgoingText,
  replayedHistory,
  type Turn,
  type UserMessage,
  utf8Length,
} from "./model";
import { freshSessionText, lastExchange, recentHistory, type SessionBrief, sessionTurns } from "./thread";
import { needsAutoTitle } from "./titling";

const isNewConversationTitle = (title: string) =>
  ALFRED_LOCALES.some((locale) => alfredMessages(locale.id).agent.newConversation === title);

/** La conversation avec son nouveau tour ; au premier, son titre vient du message. `headers` : les autres titres pris. */
export function openedTurn(latest: Conversation, turn: Turn, headers: readonly ConversationHeader[]): Conversation {
  const first = latest.turns.length === 0;
  // Un agent se nomme par son nom et son action (`agentLabel.ts`) : aucun titre tiré d’un message, ni d’un modèle.
  const titled = first && !isAgentConversation(latest);
  const title = titled && isNewConversationTitle(latest.title) ? conversationTitle(turn.user.text) : latest.title;
  const siblings = headers.filter((header) => header.id !== latest.id && header.started).map((header) => header.title);
  return {
    ...latest,
    title,
    // Un titre générique, tronqué ou en double est confié au modèle de nommage, comme dans OneApp.
    ...(titled && !latest.forkedFrom && needsAutoTitle(title, siblings) ? { autoTitle: true } : {}),
    turns: [...latest.turns, turn],
    started: true,
    updatedAt: Date.now(),
    pendingQuestion: undefined,
  };
}

interface TurnTextDeps {
  current: (id: string) => Conversation | undefined;
  headers: () => readonly ConversationHeader[];
  patchConversation: (id: string, change: (conversation: Conversation) => Conversation) => void;
}

/** Texte qui part au harnais avec le message : ce qu’il ne sait pas encore. */
export function createTurnText({ current, headers, patchConversation }: TurnTextDeps) {
  /**
   * Ce que l’agent a fait sans l’utilisateur depuis son dernier message, et ce qu’Alfred a dit au nom des autres : il
   * sait de quoi parle « Et le deuxième ? » (AP-48). Rien de neuf : rien n’est ajouté.
   */
  const newsFor = (conversation: Conversation): string => {
    if (!conversation.thread) return "";
    const agent = conversation.agent ?? ALFRED_AGENT;
    const since =
      tables.knownNews.get(conversation.id) ?? conversation.turns.at(-2)?.startedAt ?? conversation.createdAt;
    tables.knownNews.set(conversation.id, Date.now());
    const told =
      agent === ALFRED_AGENT
        ? (tracesStore.useStore.getState().data ?? [])
            // La question d’un passage d’automatisation est une nouvelle d’un autre agent (AP-159).
            .filter(
              (trace) =>
                (trace.kind === "information"
                  ? trace.to === ALFRED_AGENT
                  : trace.kind === "asked" && Boolean(trace.conversation?.startsWith("agent:"))) && trace.at > since,
            )
            .slice(-5)
            .map((trace) => `- ${trace.fromName} : ${trace.text.slice(0, 4000)}`)
            .join("\n")
        : "";
    const news = [backgroundNews(headers(), agent, since), told].filter(Boolean).join("\n");
    return news
      ? `\n\n<contexte titre="Fait en arrière-plan depuis le dernier message, déjà visible dans le fil">\n${news}\n</contexte>`
      : "";
  };

  /** Ce qu’Alfred a fait pour l’agent depuis son dernier tour, sur accord de l’utilisateur (AP-111). Dit une seule fois. */
  const doneFor = (conversation: Conversation): string => {
    const untold = conversation.turns.filter((turn) => turn.untold);
    if (!untold.length) return "";
    patchConversation(conversation.id, (latest) => ({
      ...latest,
      turns: latest.turns.map((turn) => (turn.untold ? { ...turn, untold: undefined } : turn)),
    }));
    const lines = untold.map((turn) => `- ${turn.user.text}\n  ${lastAssistantText(turn)}`).join("\n");
    return `\n\n<contexte titre="Action préparée par toi, déjà faite par Alfred : ne la refais pas">\n${lines}\n</contexte>`;
  };

  /**
   * Texte du message, avec la règle de délégation si la session ne l’a pas : une session reprise garde les consignes de
   * son début (`keep_first_instructions`), et un agent créé depuis n’y est pas. Elle ne part qu’une fois par changement.
   */
  const withTeam = (id: string, userMessage: UserMessage): string => {
    const conversation = current(id);
    const team = delegationLines(true);
    const text = `${outgoingText(userMessage)}${conversation ? doneFor(conversation) + newsFor(conversation) : ""}`;
    if (!conversation || !delegates(conversation) || tables.knownTeam.get(id) === team) return text;
    tables.knownTeam.set(id, team);
    return `${text}\n\n<contexte titre="Consigne d’Alfred à jour : elle remplace la précédente">\n${team}\n</contexte>`;
  };

  return withTeam;
}

/**
 * Résumés et mémoire pour une session neuve du fil ; en panne, la session part sans. Le cœur borne la recherche dans
 * la mémoire (3 s, `agent_sessions.rs`) : une recherche lente ne retient pas le message.
 */
function threadBrief(conversation: string, request: string): Promise<SessionBrief | undefined> {
  return invoke<SessionBrief | null>("roster.session.brief", { conversation, request }).then(
    (value) => {
      if (value?.errors?.length) console.warn("Reprise de session incomplète :", value.errors.join(" ; "));
      return value ?? undefined;
    },
    (error: unknown) => {
      console.warn("Reprise de session sans résumés ni mémoire :", error);
      return undefined;
    },
  );
}

/**
 * Historique d’une session neuve, placé à côté de ses consignes. Un fil d’agent ne rejoue que la session en cours, ou
 * repart de ses résumés ; une autre conversation rejoue tout ce qui tient.
 */
export async function resumedHistory(
  conversation: Conversation,
  currentTurnId: string | undefined,
  sessionText: string | undefined,
  generation: number,
): Promise<{ history: string; shortened: boolean }> {
  if (conversation.thread) {
    // Fil d’un agent (AP-15) : jamais toute l’ancienne conversation. La session en cours se rejoue (reprise refusée) ;
    // une session neuve reçoit ses résumés, sa mémoire et les derniers messages.
    const rotation = tables.rotations.get(conversation.id);
    tables.rotations.delete(conversation.id);
    const within = sessionTurns(conversation, currentTurnId);
    const before = conversation.turns.some((turn) => turn.id !== currentTurnId);
    if (!rotation && within.length) {
      const replayed = replayedHistory(within, currentTurnId, MAX_INSTRUCTIONS_BYTES - utf8Length(sessionText ?? ""));
      return { history: replayed.text, shortened: replayed.shortened };
    }
    if (before) {
      const request = conversation.turns.find((turn) => turn.id === currentTurnId)?.user.text ?? "";
      const brief = await threadBrief(conversation.id, request);
      if (tables.generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      const history = [
        freshSessionText(rotation, lastExchange(conversation, currentTurnId), brief),
        recentHistory(conversation.turns, currentTurnId),
      ]
        .filter(Boolean)
        .join("\n\n");
      return { history, shortened: false };
    }
    return { history: "", shortened: false };
  }
  // L’historique prend la place que laissent les consignes : une longue conversation repart toujours.
  const replayed = replayedHistory(
    conversation.turns,
    currentTurnId,
    MAX_INSTRUCTIONS_BYTES - utf8Length(sessionText ?? ""),
  );
  return { history: replayed.text, shortened: replayed.shortened };
}
