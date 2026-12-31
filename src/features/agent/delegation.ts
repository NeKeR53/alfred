/**
 * Délégation entre agents : une conversation coordinatrice confie des tâches à d’autres agents (outil `delegate`).
 * Rust valide le lot, garde les tâches et décide lesquelles sont prêtes (`src-tauri/src/agents/delegation.rs`) ; la
 * coquille lance la conversation de chaque tâche prête, lit son contrat de retour à la fin du tour, le rend à Rust
 * et relance la coordinatrice avec le rapport.
 *
 * Toute conversation ouverte par l’utilisateur peut déléguer : elle devient coordinatrice à son premier
 * `alfred delegate` (événement `agent:coordinator`). L’utilisateur peut aussi la marquer (« Répartir le travail »),
 * et une page la lance avec `coordinator: true`. Un délégué délègue aussi (AP-101) : il attend ses tâches dans son tour, et elles s’arrêtent avec lui.
 *
 * Un délégué reprend le harnais, le modèle et l’effort de la coordinatrice, sauf ce que sa tâche précise : Rust les
 * résout quand la tâche part (`claim`), la conversation du délégué les affiche et sa session les reçoit. Une tâche
 * portée par un module (`module`) prend ceux du module, tels quels ; la coordinatrice montre le changement
 * (`entrusted`, « Tâche confiée à OpenCode · qwen3 (module Notes) »).
 *
 * Les tâches partent dans l’interface qui tient la coordinatrice : `claim` donne l’interface (`INTERFACE_ID`) et les
 * tâches qu’elle fait déjà avancer. Une tâche dont la session s’est fermée avant son rapport (rechargement, CLI
 * arrêté) revient « à reprendre » : son délégué reçoit un message de reprise dans sa conversation, qui garde sa
 * session de CLI ; s’il avait déjà fini, son contrat est lu sans le relancer.
 *
 * La coordinatrice pilote ses délégués (`relaunch_task`, `add_to_task`, `stop_task`, `archive_task`) : Rust garde
 * l’action dans la tâche et `claim` la rend ici (`message`, `stop`, `archive`, ou `continue` pour une relance dans la
 * conversation du délégué). Une précision part dans la conversation du délégué sans interrompre sa réponse ; son tour
 * attendu se prolonge jusqu’à la fin de la précision, si bien que la tâche ne rend qu’un rapport. Le rapport d’une
 * tâche arrêtée est ignoré par Rust : la coordinatrice n’est pas relancée.
 *
 * Un agent n’a qu’un fil (AP-46) : la mission qu’Alfred lui confie (`thread`) y arrive comme un message, attend son
 * tour derrière ce qui s’y fait déjà, et l’utilisateur la lit là. La tâche suit ses propres tours (`mission-<tâche>:`),
 * jamais ceux de l’utilisateur ; l’arrêter n’arrête qu’eux. Un délégué sans agent (worker) garde sa conversation.
 */

import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { extractJson } from "../../lib/jsonSchema";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import { ALFRED_AGENT, BUILDER_AGENT } from "../roster/api";
import { isSpokenRequest, spokenContext } from "../voice/api";
import { taskAction } from "./agentLabel";
import { core, coreEvents } from "./core";
import type { Autonomy, Provider } from "./harness";
import { INTERFACE_ID, releaseOrphans } from "./harness/native";
import {
  finalQuestion,
  lastAssistantText,
  MISSION_TURN,
  requestTurn,
  splitReport,
  TASK_EXTRA_TURN,
  TASK_TURN,
  type Turn,
} from "./model";
import type { AgentStore } from "./storeTypes";
import { threadOf } from "./thread";
import { ensureThreadIn } from "./threadSearch";
import { waitForTurn } from "./turnWaits";

interface ClaimedTask {
  id: string;
  coordinator: string;
  /**
   * `start` : nouvelle conversation ; `resume` : reprise dans `conversation` (avec les précisions `message`) ;
   * `continue` : relance dans `conversation`, avec la consigne `message` ; `report` : `message` à déposer.
   * Actions de la coordinatrice sur `conversation` : `message` (précision), `stop`, `archive`.
   */
  launch?: "start" | "resume" | "continue" | "report" | "message" | "stop" | "archive";
  conversation?: string | null;
  message?: string;
  key: string;
  goal: string;
  cwd: string;
  autonomy: Autonomy;
  /** Harnais, modèle et effort résolus par Rust : ceux de la tâche, sinon ceux de la coordinatrice. */
  provider?: Provider | null;
  model?: string | null;
  effort?: string | null;
  /** Modèle et effort repris de la coordinatrice : gardés tels quels, même absents (choix par défaut du CLI). */
  inherited?: boolean;
  /** Tâche portée par un module : le délégué tourne sur le harnais et le modèle du module, et n’atteint que lui. */
  module?: string | null;
  moduleName?: string;
  secret?: boolean;
  /** Agent d’Alfred qui mène la tâche (`send_to_agent`, AP-8) : la conversation du délégué est la sienne. */
  agent?: string | null;
  /** Mission menée dans le fil unique de l’agent (AP-46), avec les règles qui partent avec elle. */
  thread?: boolean;
  agentName?: string;
  rules?: string;
}

/** Consigne de fin d’un délégué : le contrat de retour que la coordinatrice reçoit. */
export const RETURN_CONTRACT = [
  "Tu es un agent délégué : une coordinatrice t’a confié cette tâche et attend ton rapport.",
  "Fais exactement ce que la tâche demande, sans plus : ne relis ni skill ni fichier qui ne sert pas cette tâche.",
  "Donne dans ta réponse tout le contenu demandé, pas un résumé : dix mails demandés, les dix mails, un par un. La coordinatrice reçoit ta réponse entière et s’en sert pour répondre à l’utilisateur.",
  "Une question de la coordinatrice appelle toujours une réponse, dans le `summary` de ton rapport.",
  "Quand tu as terminé (ou si tu ne peux pas continuer), finis ta réponse par un bloc ```json qui suit ce contrat :",
  '{ "status": "success" | "partial" | "failed" | "needs_information" | "cancelled", "summary": "600 caractères au plus", "artifacts": ["chemins relatifs à ton dossier de travail"], "questions": ["ce qu’il te manque"] }',
].join("\n");

/** Message de reprise d’un délégué dont la session a été coupée avant son rapport. */
export const RESUME_MESSAGE = [
  "Ta session a été coupée avant ton rapport (Alfred a été rechargé ou ton CLI s’est arrêté).",
  "Reprends ta tâche là où tu t’es arrêté, sans refaire ce qui est déjà fait.",
].join(" ");

/** Message d’un délégué relancé dans sa conversation sans consigne. */
export const RELAUNCH_MESSAGE =
  "La coordinatrice te relance : reprends ta tâche là où tu t’es arrêté, sans refaire ce qui est déjà fait.";

/** Préfixe des messages de précision d’une tâche dans la conversation de son délégué. */
const extraId = (taskId: string) => `${TASK_EXTRA_TURN}${taskId}:`;

/** Contrat lu dans le dernier message ; sans bloc lisible, la tâche est en échec. */
function readContract(message: string): Record<string, unknown> {
  try {
    const value = extractJson(message);
    if (value && typeof value === "object" && !Array.isArray(value)) return value as Record<string, unknown>;
  } catch {
    // Pas de bloc JSON : la tâche est rendue en échec, avec le texte comme rapport.
  }
  return { status: "failed", summary: "Le délégué n’a pas rendu de contrat de retour lisible." };
}

/** Tâches que cette interface fait avancer. */
const running = new Set<string>();
/** Tâches dont cette interface attend le tour du délégué (et pas encore le rapport) : elles reçoivent une précision. */
const listening = new Map<string, string>();

/** Tâches arrêtées par l’utilisateur (AP-80) : leur compte rendu en route ne relance pas la coordinatrice. */
const stopped = new Set<string>();

/** Tâches relancées, et quand : la demande qui les a relancées compte, pas celle qui les avait créées. */
const relaunched = new Map<string, number>();

/** Contrat de retour d’un tour fini du délégué. */
function contractOf(turn: Turn) {
  const message = lastAssistantText(turn);
  const contract =
    turn.status === "error" || turn.status === "cancelled"
      ? { status: turn.status === "cancelled" ? "cancelled" : "failed", summary: turn.error ?? "Tour interrompu." }
      : readContract(message);
  return { contract, message };
}

/**
 * Dépose le rapport dans la coordinatrice, si elle n’est pas archivée. Demandé à la voix, le travail a sa réponse à voix
 * haute (AP-134) : le rapport porte la demande vocale, et la coquille dit la réponse de la coordinatrice à la fin de ce
 * tour. Demandé au clavier, il se lit. `since` : quand la tâche a été confiée ; l’utilisateur a pu dire ou écrire autre
 * chose depuis.
 */
async function notifyCoordinator(
  agents: AgentStore,
  coordinator: string,
  message: string,
  taskId: string,
  since?: number,
) {
  await agents.getState().ensureLoaded(coordinator);
  const conversation = agents.getState().loaded[coordinator];
  if (conversation?.archived !== false || stopped.has(taskId)) return;
  const spoken = isSpokenRequest(requestTurn(conversation.turns, relaunched.get(taskId) ?? since)?.user);
  relaunched.delete(taskId);
  await agents.getState().send(
    coordinator,
    {
      text: message,
      attachments: [],
      contexts: spoken ? [spokenContext()] : [],
      ...(spoken ? { spoken: true } : {}),
    },
    { messageId: `${TASK_TURN}${taskId}:${Date.now()}` },
  );
}

/**
 * La suite d’une mission déjà rendue (AP-151) : le cœur écrit le message, en retenant ce qu’un module secret ne doit pas
 * dire à la coordinatrice.
 */
export async function reportFollowUp(agents: AgentStore, taskId: string, turn: Turn) {
  const followed = await core.agentsTasksFollowUp<{ coordinator: string; message: string; since?: number } | null>({
    id: taskId,
    text: splitReport(lastAssistantText(turn)).text || (turn.error ?? ""),
  });
  if (followed) await notifyCoordinator(agents, followed.coordinator, followed.message, taskId, followed.since);
}

/** Rend le contrat à Rust et relance la coordinatrice avec le rapport. */
async function reportTask(agents: AgentStore, task: ClaimedTask, contract: Record<string, unknown>, text: string) {
  const reported = await core.agentsTasksReport<{
    coordinator: string;
    message?: string;
    ignored?: boolean;
    since?: number;
  }>({
    id: task.id,
    contract,
    text,
  });
  // Tâche arrêtée par la coordinatrice : elle n’attend pas ce rapport.
  if (reported.ignored || !reported.message) return;
  await notifyCoordinator(agents, reported.coordinator, reported.message, task.id, reported.since);
}

/**
 * Envoie `text` au délégué, attend la fin de son tour et rend son contrat. Une précision de la coordinatrice reçue
 * pendant le tour le prolonge : glissée dans la réponse, ou partie à sa suite, c’est la fin de ce dernier tour qui
 * fait le rapport.
 */
async function runTurn(agents: AgentStore, task: ClaimedTask, conversation: string, text: string) {
  // Arrêtée pendant que sa conversation s’ouvrait : son message ne part pas.
  if (stopped.has(task.id)) return;
  const done = waitForTurn(conversation);
  listening.set(task.id, conversation);
  try {
    await agents.getState().send(conversation, { text, attachments: [], contexts: [] });
    let turn = await done;
    for (;;) {
      const last = agents.getState().loaded[conversation]?.turns.at(-1);
      if (last?.status !== "running" || last.id === turn.id) break;
      turn = await waitForTurn(conversation);
    }
    listening.delete(task.id);
    // Une précision restée dans la file (tour arrêté ou en erreur) n’a plus de tour à suivre.
    const store = agents.getState();
    for (const item of store.runtime[conversation]?.queued ?? [])
      if (item.id.startsWith(extraId(task.id))) store.unqueue(conversation, item.id);
    const { contract, message } = contractOf(turn);
    await reportTask(agents, task, contract, message);
  } finally {
    listening.delete(task.id);
  }
}

/** Fin d’une mission menée dans un fil : l’utilisateur y lit la réponse, Alfred reçoit le bloc. */
export const MISSION_REPORT = [
  "Réponds d’abord en clair, avec tout le contenu demandé, pas un résumé : dix mails demandés, les dix mails, un par un. L’utilisateur le lit dans ton fil, et Alfred reçoit ta réponse entière pour lui répondre.",
  "Puis finis ta réponse par un bloc de code de langage alfred-report, que seul Alfred lit :",
  '{ "status": "success" | "partial" | "failed" | "needs_information", "summary": "600 caractères au plus", "artifacts": ["chemins relatifs à ton dossier de travail"], "questions": ["ce qu’il te manque"] }',
].join("\n");

/** Début de l’identifiant de tous les messages d’une mission dans le fil de son agent. */
const missionId = (taskId: string) => `${MISSION_TURN}${taskId}:`;

/** Missions suivies ici : leur fil, et de quoi cesser d’attendre quand la coordinatrice les arrête. */
const missions = new Map<string, { thread: string; stop: () => void }>();

/** Messages de la mission encore dans la file, et son dernier tour. */
function missionState(agents: AgentStore, taskId: string, thread: string) {
  const { loaded, runtime } = agents.getState();
  const prefix = missionId(taskId);
  return {
    queued: (runtime[thread]?.queued ?? []).filter((item) => item.id.startsWith(prefix)),
    turn: (loaded[thread]?.turns ?? []).filter((turn) => turn.id.startsWith(prefix)).at(-1),
  };
}

/** Se résout quand la mission n’est plus ni en file ni dans le fil : l’utilisateur a retiré le message. */
function removedFromQueue(agents: AgentStore, taskId: string, thread: string) {
  let release = () => {};
  const removed = new Promise<undefined>((resolve) => {
    const gone = () => {
      const { queued, turn } = missionState(agents, taskId, thread);
      return !queued.length && !turn;
    };
    release = agents.subscribe((state, before) => {
      if (state.runtime[thread]?.queued === before.runtime[thread]?.queued || !gone()) return;
      // Un message qui part quitte la file, puis devient aussitôt un tour : on regarde après ce passage.
      queueMicrotask(() => gone() && resolve(undefined));
    });
  });
  return { removed, release };
}

/**
 * Attend la fin de la mission dans le fil. D’autres tours peuvent finir avant le sien, et un message de l’utilisateur
 * glissé dans sa réponse la prolonge : la fin de cette réponse vaut pour les deux (AP-38). `undefined` : retirée de la
 * file par l’utilisateur.
 */
async function missionTurn(
  agents: AgentStore,
  taskId: string,
  thread: string,
  removed: Promise<undefined>,
): Promise<Turn | undefined> {
  for (;;) {
    const ended = await Promise.race([waitForTurn(thread), removed]);
    const { queued, turn } = missionState(agents, taskId, thread);
    if (!ended) return undefined;
    if (queued.length) {
      // Après un arrêt ou une erreur, la file attend l’utilisateur : une mission, elle, part quand même.
      if (ended.status !== "done" && agents.getState().runtime[thread]?.status === "idle")
        await agents.getState().sendQueuedNow(thread, queued[0].id);
      continue;
    }
    if (turn && turn.status !== "running") return turn.id === ended.id ? turn : ended;
  }
}

/** Compte rendu d’une mission menée dans un fil. Sans bloc lisible, la réponse elle-même en tient lieu. */
function missionContract(turn: Turn | undefined) {
  if (!turn)
    return { contract: { status: "cancelled", summary: "L’utilisateur a retiré la mission de la file." }, message: "" };
  const { text, report } = splitReport(lastAssistantText(turn));
  if (turn.status === "cancelled")
    return {
      contract: { status: "cancelled", summary: "L’utilisateur a arrêté la mission dans le fil de l’agent." },
      message: text,
    };
  if (turn.status === "error")
    return { contract: { status: "failed", summary: turn.error ?? "Tour interrompu." }, message: text };
  const question = finalQuestion(text);
  if (question)
    return {
      contract: { status: "needs_information", summary: text.slice(0, 600), questions: [question] },
      message: text,
    };
  const read = report === undefined ? undefined : readContract(report);
  if (read?.summary) return { contract: read, message: text };
  return text
    ? { contract: { status: "partial", summary: text.slice(0, 600) }, message: text }
    : { contract: { status: "failed", summary: "L’agent n’a rien répondu." }, message: "" };
}

/** Message d’une mission dans le fil : ce que l’utilisateur lit, et les règles, pour l’agent seul. */
function missionMessage(task: ClaimedTask, text: string, goal?: string) {
  const rules = [task.rules, goal ? `Mission d’origine : ${goal}` : "", MISSION_REPORT].filter(Boolean).join("\n\n");
  const action = taskAction(task.key, task.agentName ?? undefined);
  return {
    text,
    attachments: [],
    contexts: [{ id: crypto.randomUUID(), title: `Mission « ${task.key} »`, text: rules, hidden: true }],
    ...(action ? { action } : {}),
    mission: {
      task: task.id,
      coordinator: task.coordinator,
      from: "Alfred",
      to: task.agentName ?? task.agent ?? "",
    },
  };
}

/** Mène la mission dans le fil jusqu’à son compte rendu ; `text` absent : elle y est déjà, en file ou en cours. */
async function runMission(agents: AgentStore, task: ClaimedTask, thread: string, text?: string, goal?: string) {
  if (stopped.has(task.id)) return;
  const { removed, release } = removedFromQueue(agents, task.id, thread);
  const halted = new Promise<"stopped">((resolve) => {
    missions.set(task.id, { thread, stop: () => resolve("stopped") });
  });
  const done = missionTurn(agents, task.id, thread, removed);
  listening.set(task.id, thread);
  try {
    const store = agents.getState();
    if (text !== undefined)
      await store.send(thread, missionMessage(task, text, goal), { messageId: `${missionId(task.id)}${Date.now()}` });
    else {
      const [waiting] = missionState(agents, task.id, thread).queued;
      if (waiting && (store.runtime[thread]?.status ?? "idle") === "idle")
        await store.sendQueuedNow(thread, waiting.id);
    }
    const turn = await Promise.race([done, halted]);
    listening.delete(task.id);
    // Arrêtée par la coordinatrice : elle n’attend pas de rapport.
    if (turn === "stopped") return;
    const { contract, message } = missionContract(turn);
    await reportTask(agents, task, contract, message);
  } finally {
    release();
    listening.delete(task.id);
    missions.delete(task.id);
  }
}

/** Dépose la mission dans le fil unique de l’agent (AP-46). */
async function startMission(agents: AgentStore, task: ClaimedTask) {
  const thread = await ensureThreadIn(agents, task.agent ?? undefined, {
    name: task.agentName,
    provider: task.provider,
    model: task.model,
    effort: task.effort,
  });
  await agents.getState().ensureLoaded(thread);
  const conversation = agents.getState().loaded[thread];
  try {
    if (!conversation) throw new Error(agents.getState().loadError ?? "Le fil de l’agent est illisible.");
    await core.agentsTasksAttach({
      id: task.id,
      conversation: thread,
      thread: true,
      provider: conversation.provider,
      model: conversation.model ?? null,
    });
  } catch (error) {
    // Refus du cœur (modèle secret) ou fil illisible : Alfred l’apprend, au lieu d’attendre pour rien.
    await reportTask(agents, task, { status: "failed", summary: errorMessage(error).slice(0, 600) }, "");
    return;
  }
  const { coordinator } = task;
  if (agents.getState().loaded[coordinator] && !agents.getState().loaded[coordinator].coordinator)
    agents.getState().update(coordinator, { coordinator: true });
  await runMission(agents, task, thread, task.goal);
}

/** Reprend une mission coupée avant son compte rendu, dans le fil : elle a pu finir, ou attendre encore son tour. */
async function resumeMission(agents: AgentStore, task: ClaimedTask, thread: string) {
  const { queued, turn } = missionState(agents, task.id, thread);
  if (queued.length || turn?.status === "running") return runMission(agents, task, thread);
  if (turn?.status === "done" && lastAssistantText(turn)) {
    const { contract, message } = missionContract(turn);
    return reportTask(agents, task, contract, message);
  }
  const extra = task.message ? `\n\n${task.message}` : "";
  return turn
    ? runMission(agents, task, thread, `${RESUME_MESSAGE}${extra}`, task.goal)
    : runMission(agents, task, thread, `${task.goal}${extra}`);
}

/** Précision ou arrêt d’une mission menée dans un fil : seuls ses propres tours sont touchés. */
async function runMissionAction(agents: AgentStore, task: ClaimedTask, thread: string) {
  const store = agents.getState();
  const { queued } = missionState(agents, task.id, thread);
  const last = store.loaded[thread]?.turns.at(-1);
  const answering = last?.status === "running" && last.id.startsWith(missionId(task.id));
  if (task.launch === "message") {
    // Pendant un autre travail, la précision suit la mission dans la file au lieu de se glisser dans cette réponse.
    await store.send(thread, missionMessage(task, task.message ?? ""), {
      ...(answering ? { now: true, keepReply: true } : {}),
      messageId: `${missionId(task.id)}${Date.now()}`,
    });
    return;
  }
  if (task.launch !== "stop") return;
  missions.get(task.id)?.stop();
  for (const item of queued) store.unqueue(thread, item.id);
  if (answering) await store.cancel(thread);
}

/** Missions en train d’entrer dans le fil de chaque agent : deux missions reçues ensemble ne le croient pas libre. */
const entering = new Map<string, string>();

/**
 * Le fil de l’agent est-il pris ? Une mission de plus part alors chez un sous-agent, qui a la même fiche, au lieu
 * d’attendre dans la file (AP-49). Builder ne mène qu’une mission à la fois : deux changements de page se marcheraient
 * dessus.
 */
function threadBusy(agents: AgentStore, agent: string): boolean {
  if (agent === BUILDER_AGENT) return false;
  if (entering.has(agent)) return true;
  const { headers, runtime } = agents.getState();
  const state = runtime[threadOf(headers, agent).thread?.id ?? ""];
  return state !== undefined && (state.status !== "idle" || state.queued.length > 0);
}

async function startTask(agents: AgentStore, task: ClaimedTask) {
  const agent = task.agent ?? ALFRED_AGENT;
  if (task.thread && !threadBusy(agents, agent)) {
    entering.set(agent, task.id);
    return startMission(agents, task).finally(() => {
      if (entering.get(agent) === task.id) entering.delete(agent);
    });
  }
  const store = agents.getState();
  const coordinator = store.loaded[task.coordinator];
  const conversation = store.create({
    title: `${task.key} · délégué`,
    cwd: task.cwd,
    autonomy: task.autonomy,
    ...(task.provider ? { provider: task.provider } : coordinator ? { provider: coordinator.provider } : {}),
    ...(task.model ? { model: task.model } : {}),
    ...(task.effort ? { effort: task.effort } : {}),
    ...(task.agent ? { agent: task.agent } : {}),
  });
  store.update(conversation.id, {
    parent: task.coordinator,
    taskKey: task.key,
    // Le modèle par défaut du CLI, repris de la coordinatrice, le reste : les choix des réglages ne le remplacent pas.
    ...(task.inherited ? { model: task.model ?? undefined, effort: task.effort ?? undefined } : {}),
    ...(task.module && task.provider
      ? {
          entrusted: {
            provider: task.provider,
            ...(task.model ? { model: task.model } : {}),
            module: task.moduleName ?? task.module,
            ...(task.secret ? { secret: true } : {}),
          },
        }
      : {}),
  });
  if (coordinator && !coordinator.coordinator) store.update(task.coordinator, { coordinator: true });
  await core.agentsTasksAttach({ id: task.id, conversation: conversation.id });
  // Sous-agent d’un agent occupé : la mission garde ses règles.
  const rules = task.thread && task.rules ? `\n\n${task.rules}` : "";
  await runTurn(agents, { ...task, thread: false }, conversation.id, `${task.goal}${rules}\n\n${RETURN_CONTRACT}`);
}

/**
 * Reprend la tâche d’un délégué coupé : son tour arrêté avait-il fini (contrat lisible) ? Son contrat part tel quel.
 * Sinon il reçoit le message de reprise. Sa conversation absente ou archivée : la tâche est rendue en échec.
 */
async function resumeTask(agents: AgentStore, task: ClaimedTask) {
  const id = task.conversation ?? "";
  await agents.getState().ensureLoaded(id);
  const conversation = agents.getState().loaded[id];
  if (!conversation || conversation.archived) {
    await reportTask(
      agents,
      task,
      { status: "failed", summary: "La conversation du délégué a été archivée ou supprimée." },
      "",
    );
    return;
  }
  if (task.thread) return resumeMission(agents, task, id);
  const last = conversation.turns.at(-1);
  const finished = last && last.status === "done" ? lastAssistantText(last) : "";
  const contract = finished ? readContract(finished) : undefined;
  if (contract && contract.status !== "failed") {
    await reportTask(agents, task, contract, finished);
    return;
  }
  const extra = task.message ? `\n\n${task.message}` : "";
  await runTurn(agents, task, id, `${RESUME_MESSAGE}${extra}\n\n${RETURN_CONTRACT}`);
}

/** Relance le délégué dans sa conversation, qui garde son contexte, avec la consigne de la coordinatrice. */
async function continueTask(agents: AgentStore, task: ClaimedTask) {
  const id = task.conversation ?? "";
  await agents.getState().ensureLoaded(id);
  const conversation = agents.getState().loaded[id];
  if (!conversation || conversation.archived) {
    await reportTask(
      agents,
      task,
      {
        status: "failed",
        summary: "La conversation du délégué a été archivée ou supprimée : relance-la avec `fresh`.",
      },
      "",
    );
    return;
  }
  // Une précision ou une question reportée (le tour venait de finir) porte déjà son en-tête.
  const text = !task.message
    ? RELAUNCH_MESSAGE
    : /^(Précision|Question) de la coordinatrice : /.test(task.message)
      ? task.message
      : `Précision de la coordinatrice : ${task.message}`;
  if (task.thread) return runMission(agents, task, id, task.message ?? RELAUNCH_MESSAGE, task.goal);
  await runTurn(agents, task, id, `${text}\n\n${RETURN_CONTRACT}`);
}

/**
 * Exécute une action de la coordinatrice sur la conversation de son délégué. Une précision arrivée quand son tour
 * vient de finir revient à Rust, qui relance le délégué avec elle.
 */
async function runAction(agents: AgentStore, task: ClaimedTask) {
  const conversation = task.conversation ?? "";
  const store = agents.getState();
  if (task.launch === "message") {
    if (listening.get(task.id) !== conversation) {
      await core.agentsTasksDefer({ id: task.id, text: task.message ?? "" });
      return;
    }
    if (task.thread) return runMissionAction(agents, task, conversation);
    await store.send(
      conversation,
      { text: `${task.message ?? ""}\n\n${RETURN_CONTRACT}`, attachments: [], contexts: [] },
      { now: true, keepReply: true, messageId: `${extraId(task.id)}${Date.now()}` },
    );
    return;
  }
  await store.ensureLoaded(conversation);
  if (!agents.getState().loaded[conversation]) return;
  if (task.thread) await runMissionAction(agents, task, conversation);
  else if (task.launch === "stop") await store.cancel(conversation);
  else if (!agents.getState().loaded[conversation]?.archived) await store.archive(conversation);
}

async function runTask(agents: AgentStore, task: ClaimedTask) {
  if (running.has(task.id)) return;
  running.add(task.id);
  // Relancée, elle compte de nouveau.
  if (task.launch !== "report") stopped.delete(task.id);
  if (task.launch === "continue") relaunched.set(task.id, Date.now());
  try {
    if (task.launch === "report") await notifyCoordinator(agents, task.coordinator, task.message ?? "", task.id);
    else if (task.launch === "resume") await resumeTask(agents, task);
    else if (task.launch === "continue") await continueTask(agents, task);
    else await startTask(agents, task);
  } finally {
    running.delete(task.id);
  }
}

const ACTIONS = new Set(["message", "stop", "archive"]);

/**
 * Lance les tâches prêtes et reprend les tâches interrompues de cette interface. Les sessions du chargement précédent
 * sont fermées d’abord : leurs tâches passent « interrompues » et repartent ici.
 */
export async function runReadyTasks(agents: AgentStore) {
  await releaseOrphans();
  const claimed = await core.agentsTasksClaim<ClaimedTask[] | null>({
    owner: INTERFACE_ID,
    busy: [...running],
    listening: [...listening.keys()],
  });
  // Les actions de la coordinatrice d’abord, dans l’ordre (arrêt, puis archivage) ; puis les tâches.
  const tasks: ClaimedTask[] = [];
  for (const task of claimed ?? []) {
    if (ACTIONS.has(task.launch ?? "")) await runAction(agents, task).catch(() => undefined);
    else tasks.push(task);
  }
  await Promise.all(tasks.map((task) => runTask(agents, task).catch(() => undefined)));
}

let bound = false;

export function bindDelegation(agents: AgentStore) {
  if (bound) return;
  bound = true;
  // Une conversation ouverte par l’utilisateur devient coordinatrice à son premier `alfred delegate`.
  coreEvents.agentCoordinator((payload) => {
    const conversation = (payload as { conversation?: string } | null)?.conversation;
    if (conversation && agents.getState().loaded[conversation])
      agents.getState().update(conversation, { coordinator: true });
  });
  coreEvents.agentTasks(() => void runReadyTasks(agents).catch(() => undefined));
  onCoreCatchUp(() => runReadyTasks(agents));
  void runReadyTasks(agents).catch(() => undefined);
}

/** Désigne (ou non) la conversation comme coordinatrice : elle reçoit les outils de délégation. */
export async function setCoordinator(
  agents: AgentStore,
  conversationId: string,
  on: boolean,
  maxMode: "complet" | "espace-de-travail" = "complet",
) {
  const conversation = agents.getState().loaded[conversationId];
  if (!conversation) return;
  await core.agentsCoordinatorSet({ conversation: conversationId, on, cwd: conversation.cwd, maxMode });
  agents.getState().update(conversationId, { coordinator: on || undefined });
}

/** Ce que le cœur a arrêté (`delegation.rs`, `Stopped`). `turn` : début de l’identifiant des tours à couper. */
interface Stopped {
  running: string[];
  turns: { conversation: string; turn: string }[];
  tasks: string[];
}

/**
 * Arrête tout ce que la conversation a confié (AP-80) : ses délégués, ses missions, et ce qu’elles ont confié à leur
 * tour. Ce qui attendait à cause d’eux quitte les files ; un compte rendu tardif ne relance personne. Rejette si un
 * arrêt est refusé, après avoir arrêté tout le reste.
 */
export async function stopEntrusted(agents: AgentStore, coordinatorId: string) {
  const result = await core.agentsTasksStop<Stopped | null>({ coordinator: coordinatorId });
  if (!result) return;
  const store = agents.getState();
  for (const task of result.tasks) {
    stopped.add(task);
    missions.get(task)?.stop();
  }
  const turns = new Map<string, string[]>();
  for (const { conversation, turn } of result.turns)
    turns.set(conversation, [...(turns.get(conversation) ?? []), turn]);
  const cut = new Set(result.running);
  for (const [conversation, prefixes] of turns) {
    const concerns = (id: string) => prefixes.some((prefix) => id.startsWith(prefix));
    for (const item of store.runtime[conversation]?.queued ?? [])
      if (concerns(item.id)) store.unqueue(conversation, item.id);
    const last = store.loaded[conversation]?.turns?.at(-1);
    if (last?.status === "running" && concerns(last.id)) cut.add(conversation);
  }
  const refused = (await Promise.allSettled([...cut].map((conversation) => store.cancel(conversation)))).find(
    (outcome) => outcome.status === "rejected",
  );
  if (refused) throw refused.reason;
}

/** La coordinatrice est archivée : ce qu’elle a confié s’arrête. Un arrêt refusé se dit : les délégués tournent encore. */
export async function stopDelegates(agents: AgentStore, coordinatorId: string) {
  await stopEntrusted(agents, coordinatorId).catch((error: unknown) =>
    notify({ title: messages().agent.list.delegatesNotStopped, description: errorMessage(error), tone: "error" }),
  );
}
