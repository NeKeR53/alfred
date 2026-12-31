/** Ouverture des sessions du harnais : reprise, session neuve, périmètre revu par le cœur. */

import { messages } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { useShell } from "../../shell/store";
import { ALFRED_AGENT, knownAgents, type RosterAgent, rosterStore } from "../roster/api";
import { currentLabel } from "./agentLabel";
import { appliedAutonomy } from "./autonomy";
import { delegationLines, sessionInstructions } from "./briefing";
import { followedCard } from "./cardSettings";
import { nextGeneration, tables } from "./conversationTables";
import { core } from "./core";
import {
  type Autonomy,
  createSession,
  type HarnessSession,
  PROVIDER_LABEL,
  type Provider,
  usableProvider,
} from "./harness";
import type { createHarnessEvents } from "./harnessEvents";
import { type Conversation, type ConversationHeader, noticeItem } from "./model";
import { useAgentPreferences } from "./panel/agentPreferences";
import type { createSessionRelease } from "./sessionRelease";
import type { AgentState } from "./storeTypes";
import { lastExchange, type SessionReason, sessionDigest, sessionHoursOf, sessionTurns } from "./thread";
import type { createThreadWriting } from "./threadWriting";
import { resumedHistory } from "./turnPreparation";

const { sessions, rotations, generations, resuming, closings, knownTeam } = tables;

const message = (error: unknown) => errorMessage(error);

/** Mode réellement appliqué (AP-100), d’après la fiche de l’agent lue par la coquille. */
const modeOf = (conversation: Conversation) =>
  appliedAutonomy(conversation, knownAgents(rosterStore.useStore.getState().data));

/**
 * Changements de la fiche de chaque agent qui règlent son harnais (dossiers, skills, outils) : la session ouverte ne les
 * a pas ; elle reprend avec eux au message suivant.
 */
const cardChanges = new Map<string, number>();

/** Borne de l’attente de la liste des agents avant un envoi : elle ne retient pas le message. */
export const CARD_WAIT_MS = 2_000;

/** Fiche lue de l’agent d’un fil ; Alfred et Builder n’en ont pas de modifiable. */
export function cardOfThread(conversation: ConversationHeader) {
  if (!conversation.thread) return undefined;
  const agents = rosterStore.useStore.getState().data?.agents;
  return agents?.find((card) => card.id === conversation.agent && !card.builtIn && !card.error);
}

export function signature(conversation: Conversation) {
  return [
    conversation.provider,
    conversation.model,
    conversation.effort,
    modeOf(conversation),
    conversation.cwd,
    conversation.module ?? "",
    cardChanges.get(conversation.agent ?? ALFRED_AGENT) ?? 0,
  ].join("|");
}

/** Péremption des sessions du fil (Réglages › Agent) ; 6 h tant que les préférences ne sont pas lues. */
export function sessionHours(): number {
  return sessionHoursOf(useAgentPreferences.getState().values.sessionHours);
}

/** Une fiche a changé ce qui règle le harnais de `agent` : sa session reprend avec elle au message suivant. */
export function noteCardChange(agent: string) {
  cardChanges.set(agent, (cardChanges.get(agent) ?? 0) + 1);
}

/** La session vivante d’une conversation, ouverte, renouvelée ou remise au diapason de la fiche de son agent. */
export function createSessionOpening({
  get,
  writing: { current, patchConversation },
  onEvent,
  shut,
}: {
  get: () => AgentState;
  writing: ReturnType<typeof createThreadWriting>;
  onEvent: ReturnType<typeof createHarnessEvents>;
  shut: ReturnType<typeof createSessionRelease>["shut"];
}) {
  /** Inscrit un avis d’Alfred dans le tour `turnId`. */
  const addNotice = (id: string, turnId: string | undefined, title: string, content: string) =>
    patchConversation(id, (conversation) => ({
      ...conversation,
      turns: conversation.turns.map((turn) =>
        turn.id === turnId ? { ...turn, items: [...turn.items, noticeItem(title, content)] } : turn,
      ),
    }));

  /**
   * Session vivante de la conversation. La session du harnais est reprise quand elle existe ; sinon, ou si le CLI
   * refuse de la reprendre, une session neuve reçoit l’historique à côté de ses consignes, et le fil le dit. `refusal` :
   * motif d’une reprise que le CLI vient de refuser (Claude Code, au premier message) ; elle n’est pas retentée.
   */
  const ensureSession = async (
    requested: Conversation,
    currentTurnId?: string,
    refusal?: string,
  ): Promise<HarnessSession> => {
    await closings.get(requested.id);
    // Fil d’un agent : une fiche changée juste avant l’envoi est relue d’abord (AP-135).
    const reading = requested.thread ? rosterStore.pending(CARD_WAIT_MS) : undefined;
    if (reading) {
      const before = generations.get(requested.id);
      await reading;
      if (generations.get(requested.id) !== before) throw new Error(messages().agent.store.sendStopped);
    }
    applyCard(requested.id);
    let conversation = current(requested.id) ?? requested;
    const live = sessions.get(conversation.id);
    let wanted = signature(conversation);
    if (live && live.signature === wanted) return live.session;
    const generation = nextGeneration(conversation.id);
    if (live) {
      sessions.delete(conversation.id);
      await shut(live);
    }
    // Page agent : l’accord, le dossier et le périmètre sont revus par le cœur avant chaque session, quel que soit le
    // harnais ou le modèle choisi ; sans eux, rien ne s’ouvre. Une reprise (« Repartir d’ici ») passe aussi par là.
    let pageInstructions: string | undefined;
    if (conversation.origin?.agent) {
      const granted = await core.agentPagesAuthorize<{ cwd: string; instructions: string }>({
        reference: conversation.origin.reference,
        conversation: conversation.id,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      pageInstructions = granted.instructions;
      // Le dossier prévu par la page suit sa déclaration ; celui qu’a choisi l’utilisateur reste le sien.
      const { cwd, origin } = conversation;
      const planned = !cwd || cwd === origin.cwd;
      const next = { cwd: planned ? granted.cwd : cwd, origin: { ...origin, cwd: granted.cwd } };
      if (next.cwd !== cwd || origin.cwd !== granted.cwd)
        patchConversation(conversation.id, (latest) => ({ ...latest, ...next }));
      conversation = { ...conversation, ...next };
      wanted = signature(conversation);
    } else if (conversation.module && !conversation.origin) {
      // Conversation Alfred liée à un module : le cœur écrit son périmètre (skills, fonctions, vues du module) et
      // rend ses consignes, avant chaque session. Un module retiré de l’espace refuse la session.
      // Il rend aussi les réglages que la session prendra après ce qu’impose le module (harnais, modèle, effort ;
      // autorisation plus large seulement avec l’accord de l’utilisateur) : la conversation les montre.
      const bound = await core.agentModulesBind<{ instructions: string; agent?: BoundAgent | null }>({
        conversation: conversation.id,
        module: conversation.module,
        provider: conversation.provider,
        model: conversation.model,
        effort: conversation.effort,
        autonomy: conversation.autonomy,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      pageInstructions = bound.instructions;
      const next = bound.agent ? boundChanges(conversation, bound.agent) : null;
      if (next) {
        patchConversation(conversation.id, (latest) => ({ ...latest, ...next }));
        conversation = { ...conversation, ...next };
        wanted = signature(conversation);
      }
    }
    // Conversation d’un agent d’Alfred (AP-6) : le cœur vérifie qu’il peut travailler (validé, Builder pour le profil
    // créateur), rattache la conversation, et rend ses consignes. Une page agent garde les siennes.
    let agentInstructions: string | undefined;
    let autonomy = modeOf(conversation);
    if (conversation.agent && conversation.agent !== ALFRED_AGENT && !conversation.origin?.agent) {
      const bound = await core.rosterBind<{ instructions: string; autonomy?: Autonomy | null }>({
        conversation: conversation.id,
        agent: conversation.agent,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      agentInstructions = bound.instructions;
      // La fiche relue à l’instant : la liste de la coquille peut ne pas être lue, ou dater d’avant un changement.
      const card = { id: conversation.agent, builtIn: false, autonomy: bound.autonomy } as RosterAgent;
      autonomy = appliedAutonomy(conversation, [card]);
    }
    if (conversation.origin && !conversation.origin.agent) {
      // Conversation lancée par une page : si son module est bâti sur un skill, le cœur donne ce skill et ses
      // fonctions à la place des consignes de construction (et le harnais ne charge pas le guide de l’espace).
      const guide = await core.agentPagesGuide<{ instructions: string | null } | null>({
        conversation: conversation.id,
        title: conversation.origin.title,
      });
      if (generations.get(conversation.id) !== generation) throw new Error(messages().agent.store.sendStopped);
      pageInstructions = guide?.instructions ?? undefined;
    }
    const shell = useShell.getState();
    const sessionText = sessionInstructions(conversation, pageInstructions, agentInstructions);
    const opened = { fresh: false, team: delegationLines(true) };
    const open = (resumeSessionId: string | undefined, history?: string) => {
      opened.fresh = resumeSessionId === undefined;
      return createSession({
        provider: conversation.provider,
        cwd: conversation.cwd,
        // Une page agent n’ouvre pas tout l’espace à son harnais : seulement son dossier de travail.
        spaceDir: conversation.origin?.agent ? undefined : shell.snapshot?.path,
        conversation: conversation.id,
        model: conversation.model,
        effort: conversation.effort,
        instructions: sessionText,
        history: history || undefined,
        resumeSessionId,
        autonomy,
        title: currentLabel(conversation, get().headers),
        onEvent: onEvent(conversation.id, generation, { provider: conversation.provider, model: conversation.model }),
      });
    };
    let session: HarnessSession | undefined;
    let refused = refusal;
    let shortened = false;
    if (conversation.sessionId && refused === undefined) {
      try {
        session = await open(conversation.sessionId);
        // Codex et OpenCode refusent une reprise dès l’ouverture ; Claude Code ne la refuse qu’au premier message.
        if (conversation.provider === "claude") resuming.set(conversation.id, { errors: [] });
      } catch (error) {
        // Réglage refusé (modèle disparu) : une session neuve buterait sur le même refus.
        if ((error as { detail?: { kind?: string } } | undefined)?.detail?.kind === "settings") throw error;
        // Session du harnais introuvable ou refusée : une session neuve repart de l’historique.
        refused = message(error);
      }
    }
    if (!session) {
      const resumed = await resumedHistory(conversation, currentTurnId, sessionText, generation);
      shortened = resumed.shortened;
      session = await open(undefined, resumed.history);
    }
    // Arrêtée ou remplacée pendant l’ouverture (« Arrêter », autre envoi) : ses événements seraient tous ignorés, et le
    // message suivant la reprendrait sans jamais recevoir de réponse. Elle est fermée.
    if (generations.get(conversation.id) !== generation) {
      void session.close().catch(() => undefined);
      throw new Error(messages().agent.store.sendStopped);
    }
    sessions.set(conversation.id, { session, signature: wanted });
    // Une session neuve vient de recevoir la règle du jour ; une session reprise garde ce qu’elle savait.
    if (opened.fresh) knownTeam.set(conversation.id, opened.team);
    const t = messages().agent.store;
    if (refused !== undefined) {
      // L’ancienne session n’est oubliée qu’une fois la neuve ouverte ; un harnais a pu déjà donner le nouvel identifiant.
      const old = conversation.sessionId;
      patchConversation(conversation.id, (latest) =>
        latest.sessionId === old ? { ...latest, sessionId: undefined } : latest,
      );
      addNotice(
        conversation.id,
        currentTurnId,
        t.resumeFailedTitle,
        t.resumeFailed(PROVIDER_LABEL[conversation.provider], refused),
      );
    }
    if (shortened) addNotice(conversation.id, currentTurnId, t.historyShortenedTitle, t.historyShortened);
    return session;
  };

  /**
   * Session neuve dans le fil (AP-15) : la session vivante se ferme en arrière-plan, le fil garde un repère, et le
   * relevé de la session fermée part dans le carnet de l’agent (sauf si l’agent l’a résumée lui-même). Rien de tout cela
   * ne retient le message.
   */
  const rotate = (
    id: string,
    before: Conversation,
    turnId: string,
    rotation: { reason: SessionReason; topic?: string },
  ) => {
    const live = sessions.get(id);
    sessions.delete(id);
    resuming.delete(id);
    // Les derniers événements de l’ancienne session (son « closed ») ne finissent pas le tour qui commence.
    if (live) {
      nextGeneration(id);
      void shut(live);
    }
    rotations.set(id, rotation);
    const closed = sessionTurns(before);
    const now = Date.now();
    patchConversation(id, (latest) => ({
      ...latest,
      sessionId: undefined,
      freshStart: undefined,
      session: {
        turn: turnId,
        startedAt: now,
        reason: rotation.reason,
        ...(rotation.topic ? { topic: rotation.topic } : {}),
      },
    }));
    const t = messages().agent.thread;
    const last = lastExchange(before);
    const when =
      last === undefined
        ? undefined
        : new Date(last).toLocaleString(intlLocale(), {
            day: "numeric",
            month: "short",
            hour: "2-digit",
            minute: "2-digit",
          });
    addNotice(id, turnId, t.newSession, t.newSessionDetail(rotation.reason, rotation.topic, when));
    if (rotation.reason === "fresh" && before.freshStart?.summarized) return;
    const digest = sessionDigest(closed);
    if (!digest) return;
    void core
      .rosterSessionClose({
        conversation: id,
        reason: rotation.topic ?? t.closedReason(rotation.reason),
        digest,
      })
      .catch((error: unknown) => console.warn("Relevé de session non écrit dans le carnet :", error));
  };

  /** Le fil d’un agent suit sa fiche (AP-135). Un tour en cours finit sur la session déjà ouverte. */
  const applyCard = (id: string) => {
    const conversation = current(id);
    const card = conversation && cardOfThread(conversation);
    if (!conversation || !card) return;
    const next = followedCard(conversation, card, () => usableProvider(get().defaults.provider));
    if (next) get().update(id, next);
  };

  return { addNotice, ensureSession, rotate, applyCard };
}

/** Réglages rendus par `agentModules.bind`. */
interface BoundAgent {
  provider: Provider;
  model?: string | null;
  effort?: string | null;
  autonomy: Autonomy;
}

/** Ce qui change dans la conversation pour suivre ce qu’impose son module ; rien : `null`. */
export function boundChanges(conversation: Conversation, agent: BoundAgent): Partial<Conversation> | null {
  const next: Partial<Conversation> = {};
  if (agent.provider !== conversation.provider) {
    next.provider = agent.provider;
    // Un autre harnais ne reprend pas la session : la suivante rejoue l’historique.
    next.sessionId = undefined;
  }
  if ((agent.model ?? undefined) !== conversation.model) next.model = agent.model ?? undefined;
  if ((agent.effort ?? undefined) !== conversation.effort) next.effort = agent.effort ?? undefined;
  if (agent.autonomy !== conversation.autonomy) next.autonomy = agent.autonomy;
  return Object.keys(next).length ? next : null;
}
