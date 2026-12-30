/**
 * Annonces d’Alfred sur les conversations : ce qui est affiché, ce que la pastille, la voix, l’app et le système
 * disent. C’est le seul endroit qui décide quoi annoncer à la fin d’un tour ; le tour se finit sans lui.
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { speakReply } from "../voice/api";
import { isSpokenRequest } from "../voice/spokenRequest";
import { currentLabel } from "./agentLabel";
import { isAutomationRun, threadShowing } from "./backgroundWork";
import { tables } from "./conversationTables";
import { PROVIDER_LABEL } from "./harness";
import {
  AUTOMATION_TURN,
  aboutTurn,
  type Conversation,
  hasRunningWork,
  LATERAL_TURN,
  lastAssistantText,
  markedText,
  PILL_TURN,
  plainText,
  requestTurn,
  type Turn,
  WATCH_TURN,
} from "./model";
import type { AgentState } from "./store";
import { notifySystem } from "./systemNotification";

/** Ce qui s’est passé à la fin d’un tour. */
export interface TurnEnd {
  id: string;
  /** La conversation telle qu’elle était avant la fin. */
  conversation: Conversation;
  turn: Turn;
  /** Question bloquante qui termine la réponse. */
  question: string | undefined;
  /** Tour rouvert ou complété après coup. */
  late: boolean;
  /** La conversation était affichée quand le tour a fini. */
  viewed: boolean;
  /** Suite d’une mission : Alfred en reçoit le compte rendu. */
  followed: boolean;
  /** Aucun autre tour n’a pris sa suite. */
  last: boolean;
}

/** Ce que la pastille a déjà dit d’un tour, et sa carte dans la pile (AP-130). */
interface InPill {
  told: boolean;
  card?: string | undefined;
  /** La suite d’une question répondue (AP-182) : finie, elle ne laisse aucune ligne dans la cloche. */
  settled?: boolean;
}
const UNTOLD: InPill = { told: false };

interface TurnAnnouncementsDeps {
  current: (id: string) => Conversation | undefined;
  get: () => AgentState;
}

export function createTurnAnnouncements({ current, get }: TurnAnnouncementsDeps) {
  /**
   * Conversation affichée : ouverte sur la page Agent, ou dans le panneau d’agent visible de la page affichée. Comme
   * dans OneApp, une conversation affichée ne notifie pas.
   */
  const isViewed = (id: string): boolean => {
    // Un travail de fond se lit dans le fil de son agent (AP-48).
    const shownIn = threadShowing(get().headers, id);
    if (shownIn && shownIn !== id && isViewed(shownIn)) return true;
    const shell = useShell.getState();
    if (shell.embedded[id]) return true;
    if (shell.view.kind === "agent") return get().activeId === id;
    if (shell.view.kind !== "section") return false;
    const page = shell.activeTab[shell.view.id];
    if (page && shell.pageConversation[page] === id) return true;
    return Boolean(page) && shell.agentPanel[page] === id && !shell.panelHidden[page];
  };

  /**
   * Notification d’un agent qui n’est pas affiché, reprise de `useAgentNotifications` de OneApp : « attend votre
   * réponse » (jusqu’à ce qu’on la ferme, bouton « Répondre »), « a terminé » et « s’est arrêté » (bouton « Ouvrir »),
   * une seule par tour et par sorte.
   */
  const announce = (
    kind: "attention" | "done" | "error",
    id: string,
    message?: string,
    { told: quiet, card }: InPill = UNTOLD,
  ) => {
    const conversation = current(id);
    const turnId = conversation?.turns.at(-1)?.id ?? "";
    const key = `agent-${kind}:${id}:${turnId}`;
    if (!conversation || conversation.archived || tables.announced.has(key)) return;
    tables.announced.add(key);
    const scope = PROVIDER_LABEL[conversation.provider];
    const label = currentLabel(conversation, get().headers);
    const t = messages().agent.store;
    notify({
      tone: kind === "attention" ? "warning" : kind === "done" ? "success" : "error",
      title: plainText(
        kind === "attention" ? t.awaitsAnswer(label) : kind === "done" ? t.finished(label) : t.stopped(label),
      ),
      description: kind === "done" || !message ? scope : plainText(message),
      source: scope,
      ...(kind === "attention" ? { duration: null } : {}),
      dedupeKey: key,
      ...(quiet ? { quiet: true } : {}),
      ...(card ? { card, ...(kind === "done" ? { isPlain: true } : {}) } : {}),
      action: { label: kind === "attention" ? t.answer : messages().common.open, run: () => void get().show(id) },
    });
  };

  /** Notification du système, une seule par tour et par sorte. */
  const announceSystem = (kind: string, id: string, title: string, body?: string) => {
    const conversation = current(id);
    const key = `system-${kind}:${id}:${conversation?.turns.at(-1)?.id ?? ""}`;
    if (!conversation || conversation.archived || tables.announced.has(key)) return;
    tables.announced.add(key);
    void notifySystem(plainText(title), body === undefined ? undefined : plainText(body));
  };

  /**
   * Un travail fini que l’utilisateur ne regarde pas : la pastille en montre le compte rendu d’elle-même. Rien pour un
   * tour arrêté, un délégué (sa coordinatrice rend compte), une demande de la pastille (elle a déjà sa réponse) ni un
   * passage d’automatisation (il a son journal et ses alertes). `told` quand la pastille le dit : l’app et le
   * système ne le répètent pas. `entrusted` : le travail est confié à un autre, rien n’est fini.
   */
  const reportToPill = async (id: string, turn: Turn, question?: string, late?: boolean): Promise<InPill> => {
    const conversation = current(id);
    if (!conversation || conversation.parent || conversation.archived || turn.status === "cancelled") return UNTOLD;
    // Une mission : Alfred en reçoit le compte rendu et le dit.
    if (turn.user.mission) return UNTOLD;
    // Demande de la pastille : le cœur en a la réponse, sauf une suite venue après la fin qu’il a reçue.
    // Sa question est déjà une carte, qui part avec la réponse ; une notification du système, elle, resterait (AP-158).
    if (!late && turn.id.startsWith(PILL_TURN)) {
      if (question) return { told: true };
      try {
        return { told: false, settled: (await invoke<boolean>("pill.settled", { turn: turn.id })) === true };
      } catch (error) {
        console.warn("Suite d’une question non reconnue :", error);
        return UNTOLD;
      }
    }
    if (requestTurn(conversation.turns)?.id.startsWith(AUTOMATION_TURN)) return UNTOLD;
    if (isViewed(id) && document.hasFocus()) return UNTOLD;
    const text = question || markedText(turn) || turn.error;
    if (!text) return UNTOLD;
    try {
      const report = {
        conversation: id,
        text,
        since: turn.startedAt,
        ...aboutTurn(turn),
        // La suite d’une question répondue ne se garde pas (AP-182) : un retour de sous-agent suit le tour qui l’a lancé.
        ...(tables.launchedIn.has(turn.id) ? { from: [tables.launchedIn.get(turn.id)] } : {}),
        // Le cœur a pu recevoir ce tour d’une demande de la pastille : il ne l’annonce qu’une fois (AP-161). La suite
        // d’une fin déjà reçue est un texte neuf.
        ...(late ? {} : { turn: turn.id }),
        // La réponse entière : le cœur y lit les choix de la question (AP-150).
        ...(question ? { asks: true, written: markedText(turn) } : {}),
        // Une panne se dit toujours, même après un contenu déjà annoncé.
        ...(turn.status === "error" ? { failed: true } : {}),
      };
      const answer = await invoke<{
        told: boolean;
        entrusted: boolean;
        news?: string | null;
        settled?: boolean;
      } | null>("pill.report", report);
      return {
        told: Boolean(answer?.told || answer?.entrusted),
        card: answer?.news ?? undefined,
        settled: answer?.settled,
      };
    } catch (error) {
      console.warn("Compte rendu non montré dans la pastille :", error);
      return UNTOLD;
    }
  };

  /** Dit la fin d’un tour. `inPill` : la pastille l’a déjà dit. */
  const announceEnd = (id: string, turn: Turn, question: string | undefined, viewed: boolean, inPill: InPill) => {
    const { told } = inPill;
    const conversation = current(id);
    const title = conversation ? currentLabel(conversation, get().headers) : "Alfred";
    const t = messages().agent.store;
    if (!told && question) announceSystem("attention", id, t.awaitsAnswer(title), question);
    // Le système ne prévient que de ce qui attend un geste (AP-145) : un travail fini se lit dans l’app et la barre.
    else if (!told && turn.status === "error")
      announceSystem("error", id, t.systemError(title), plainText(lastAssistantText(turn)) || undefined);
    if (viewed) return;
    // Le résultat d’une question répondue est dit et reste dans la conversation, sans ligne (AP-182).
    if (inPill.settled && !question && turn.status === "done") return;
    // Un tour arrêté que l’utilisateur n’a pas vu compte comme un échec, comme dans OneApp ; une question
    // bloquante attend sa réponse.
    const failed = turn.status === "error" || turn.status === "cancelled";
    if (question) announce("attention", id, question, inPill);
    else announce(failed ? "error" : "done", id, turn.error, inPill);
  };

  /**
   * La fin du tour se dit selon l’origine de la demande (AP-134) : le cœur choisit la phrase, ou se tait. Le texte
   * complet reste ici. Lancée sans attendre : la fin du tour ne dépend pas de la voix. Un message suivant ne la rend
   * pas muette (AP-38). Le cœur seul sait si la voix est permise : l’état lu ici peut dater.
   */
  const sayEnd = (id: string, ended: Turn, question: string | undefined, late?: boolean) => {
    // Demande dite à la pastille : le cœur en dit la réponse lui-même, sauf une suite venue après la fin qu’il a reçue.
    if (!late && !ended.user.spoken && isSpokenRequest(ended.user)) return;
    const say = async () => {
      const spoken = ended.user.spoken || isSpokenRequest(ended.user);
      const origin = spoken ? "voice" : (await isAskedByUser(id, ended.startedAt)) ? "typed" : "background";
      await speakReply({
        conversation: id,
        text: markedText(ended),
        since: ended.startedAt,
        ...(late ? {} : { turn: ended.id }),
        origin,
        // La question d’un travail confié va à qui l’a confié.
        ...(question && !current(id)?.parent && !ended.user.mission ? { question } : {}),
        ...(hasRunningWork(get().runtime[id]) ? { working: true } : {}),
      });
    };
    void say().catch((error: unknown) =>
      notify({ title: messages().voice.errors.reading, description: errorMessage(error), tone: "error" }),
    );
  };

  /**
   * L’utilisateur a-t-il demandé le travail en cours à `at` dans cette conversation (AP-134) ? Une mission et un délégué
   * suivent celle qui les a confiés. Un passage d’automatisation, un message d’un autre agent, un suivi et une
   * conversation ouverte par une page : non.
   */
  const isAskedByUser = async (id: string, at: number, seen: string[] = []): Promise<boolean> => {
    if (!get().loaded[id]) await get().ensureLoaded(id);
    const conversation = current(id);
    if (!conversation || seen.includes(id) || (conversation.origin && !conversation.parent)) return false;
    const request = requestTurn(conversation.turns, at);
    const above = conversation.parent ?? request?.user.mission?.coordinator;
    if (above) return isAskedByUser(above, at, [...seen, id]);
    return (
      request !== undefined &&
      ![AUTOMATION_TURN, LATERAL_TURN, WATCH_TURN].some((prefix) => request.id.startsWith(prefix))
    );
  };

  /** Dit et montre la fin d’un tour. Une seule annonce de chaque sorte. */
  const ended = ({ id, conversation, turn, question, late, viewed, followed, last }: TurnEnd) => {
    // La fin du tour se dit selon l’origine de la demande (AP-134) : le cœur choisit la phrase, ou se tait. Le texte
    // complet reste dans la conversation. Lancée sans attendre : la fin du tour ne dépend pas de la voix. Un message
    // suivant ne la rend pas muette (AP-38). Le cœur seul sait si la voix est permise : l’état lu ici peut dater.
    if (!followed && turn.status === "done") sayEnd(id, turn, question, late);
    // Seule la fin du dernier tour s’affiche ; la suite d’une mission est rendue à Alfred, qui la dit.
    if (!last || (followed && turn.status !== "cancelled")) return;
    // Un travail de fond ne s’annonce pas lui-même : Alfred en rend compte (AP-51). Une question sans coordinatrice
    // pour y répondre attend l’utilisateur.
    const entrusted = Boolean(conversation.parent || turn.user.mission);
    if (entrusted || (!question && (isAutomationRun(conversation) || turn.id.startsWith(AUTOMATION_TURN)))) return;
    // Une seule fois, au bon endroit : la pastille le dit et la cloche le garde ; sans elle, la surimpression et le
    // système. Sans attendre : la fin du tour ne dépend pas de la pastille.
    void reportToPill(id, turn, question, late).then((inPill) => announceEnd(id, turn, question, viewed, inPill));
  };

  /** La suite d’un tour fini faute de suite, arrivée après le message suivant : sa fin se dit à sa place. */
  const late = (id: string, turn: Turn, question: string | undefined, viewed: boolean) => {
    sayEnd(id, turn, question, true);
    void reportToPill(id, turn, question, true).then((inPill) => announceEnd(id, turn, question, viewed, inPill));
  };

  return { isViewed, announce, announceSystem, ended, late };
}
