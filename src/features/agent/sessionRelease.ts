/** Arrêt et libération des sessions des harnais : sans écran. */
import { type Live, nextGeneration, tables } from "./conversationTables";
import type { TaskFate } from "./harness";
import { type Conversation, type ConversationRuntime, hasRunningWork } from "./model";

const { sessions, interrupts, resuming, unended, closings } = tables;

export interface SessionRelease {
  current: (id: string) => Conversation | undefined;
  runtime: (id: string) => ConversationRuntime;
  /** Les tâches de la session qui part sont dites arrêtées. */
  settleTasks: (id: string) => void;
}

export function createSessionRelease({ current, runtime, settleTasks }: SessionRelease) {
  /** Ferme le CLI d’une session abandonnée ; un échec dit qu’il est déjà arrêté. */
  const shut = (live: Live, tasks?: TaskFate) => live.session.close(tasks).catch(() => undefined);

  /**
   * Interrompt et ferme la session : ses derniers événements sont ignorés et le message suivant ouvre une session
   * neuve qui reprend la conversation. `tasks` : le sort de ses commandes de fond (AP-151).
   */
  const stopSession = (id: string, tasks: TaskFate = "lost") => {
    unended.delete(id);
    settleTasks(id);
    interrupts.get(id)?.(false);
    const live = sessions.get(id);
    sessions.delete(id);
    resuming.delete(id);
    nextGeneration(id);
    if (!live) return;
    const closing = (async () => {
      await live.session.cancel(tasks).catch(() => undefined);
      await shut(live, tasks);
    })();
    closings.set(id, closing);
    void closing.finally(() => {
      if (closings.get(id) === closing) closings.delete(id);
    });
  };

  /**
   * Interrompt la réponse en cours et garde la session, comme T3 Code : le message suivant repart sans relancer le CLI.
   * Il attend que le harnais confirme l’arrêt (sa réponse à l’interruption, puis son retour au repos) ; sans cette
   * confirmation, la session est fermée. Elle l’est aussi d’emblée quand un reste pourrait atteindre le tour suivant :
   * message pas encore pris par le modèle, reprise non confirmée, tâche de fond (« Arrêter » arrête tout).
   */
  const interruptSession = (id: string, tasks: TaskFate) => {
    const live = sessions.get(id);
    const turn = current(id)?.turns.at(-1);
    const background = Object.values(runtime(id).tasks ?? {}).some(
      (task) => task.background && task.status === "running",
    );
    if (!live || turn?.status !== "running" || turn.delivery || resuming.has(id) || interrupts.has(id) || background) {
      stopSession(id, tasks);
      return;
    }
    settleTasks(id);
    const closing = (async () => {
      const idle = new Promise<boolean>((resolve) => interrupts.set(id, resolve));
      // Le cœur confirme le retour au repos, ou refuse (harnais muet au bout de son délai). L’événement de repos peut
      // arriver après sa réponse : il est attendu pour que rien de ce tour n’atteigne le suivant.
      const accepted = live.session.cancel().then(
        (interrupted) => interrupted && idle,
        () => false,
      );
      const confirmed = await Promise.race([accepted, idle.then((settled) => settled && accepted)]);
      interrupts.delete(id);
      // Fermée entre-temps par un autre chemin (archivage, erreur, autre espace) : rien de plus à faire.
      if (confirmed || sessions.get(id) !== live) return;
      sessions.delete(id);
      nextGeneration(id);
      await shut(live, tasks);
    })();
    closings.set(id, closing);
    void closing.finally(() => {
      if (closings.get(id) === closing) closings.delete(id);
    });
  };

  /** Ferme la session d’une conversation : ses derniers événements sont ignorés, le prochain message en rouvre une. */
  const dropSession = async (id: string, tasks?: TaskFate) => {
    unended.delete(id);
    settleTasks(id);
    interrupts.get(id)?.(false);
    const live = sessions.get(id);
    sessions.delete(id);
    resuming.delete(id);
    nextGeneration(id);
    if (live) await shut(live, tasks);
  };

  /**
   * Ferme les CLI de toutes les conversations (fermeture de la fenêtre, passage à un autre espace). Un suivi perdu ainsi
   * relance son agent à la réouverture, pas pendant qu’on quitte.
   */
  const closeAllSessions = () => Promise.all([...sessions.keys()].map((id) => dropSession(id, "later")));

  /**
   * Ferme le CLI des conversations au repos depuis `idleMs` ; leur prochain message rouvre une session. Une
   * conversation au travail, qui attend une réponse, dont la file n’est pas vide ou dont un sous-agent travaille garde la sienne.
   */
  const releaseIdleSessions = async (idleMs: number, now = Date.now()) => {
    const idle = [...sessions.keys()].filter((id) => {
      const conversation = current(id);
      const state = runtime(id);
      return (
        conversation &&
        state.status === "idle" &&
        !state.approvals.length &&
        !state.queued.length &&
        !hasRunningWork(state) &&
        conversation.turns.at(-1)?.status !== "running" &&
        now - conversation.updatedAt >= idleMs
      );
    });
    await Promise.all(idle.map((id) => dropSession(id)));
    return idle.length;
  };

  return { shut, stopSession, interruptSession, dropSession, closeAllSessions, releaseIdleSessions };
}
