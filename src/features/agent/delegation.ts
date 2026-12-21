/**
 * Délégation entre agents : une conversation coordinatrice confie des tâches à d’autres agents (outil `delegate`).
 * Rust valide le lot, garde les tâches et décide lesquelles sont prêtes (`src-tauri/src/agents/delegation.rs`) ; la
 * coquille lance la conversation de chaque tâche prête, lit son contrat de retour à la fin du tour, le rend à Rust
 * et relance la coordinatrice avec le rapport.
 *
 * Toute conversation ouverte par l’utilisateur peut déléguer : elle devient coordinatrice à son premier
 * `alfred delegate` (événement `agent:coordinator`). L’utilisateur peut aussi la marquer (« Répartir le travail »),
 * et une page la lance avec `coordinator: true`. Un délégué ne délègue jamais.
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
 */

import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { extractJson } from "../../lib/jsonSchema";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import { isSpokenRequest, spokenContext } from "../voice/spokenRequest";
import type { Autonomy, Provider } from "./harness";
import { INTERFACE_ID, releaseOrphans } from "./harness/native";
import { lastAssistantText, requestTurn, TASK_TURN, type Turn } from "./model";
import { useAgents, waitForTurn } from "./store";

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
}

/** Consigne de fin d’un délégué : le contrat de retour que la coordinatrice reçoit. */
export const RETURN_CONTRACT = [
  "Tu es un agent délégué : une coordinatrice t’a confié cette tâche et attend ton rapport.",
  "Fais exactement ce que la tâche demande, sans plus : ne relis ni skill ni fichier qui ne sert pas cette tâche.",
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
const extraId = (taskId: string) => `task-extra:${taskId}:`;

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
 * haute : le rapport porte la demande vocale, et la coquille dit la réponse de la coordinatrice à la fin de ce tour.
 */
async function notifyCoordinator(coordinator: string, message: string, taskId: string) {
  await useAgents.getState().ensureLoaded(coordinator);
  const conversation = useAgents.getState().loaded[coordinator];
  if (conversation?.archived !== false) return;
  const spoken = isSpokenRequest(requestTurn(conversation.turns)?.user);
  await useAgents.getState().send(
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

/** Rend le contrat à Rust et relance la coordinatrice avec le rapport. */
async function reportTask(task: ClaimedTask, contract: Record<string, unknown>, text: string) {
  const reported = await invoke<{ coordinator: string; message?: string; ignored?: boolean }>("agents.tasks.report", {
    id: task.id,
    contract,
    text,
  });
  // Tâche arrêtée par la coordinatrice : elle n’attend pas ce rapport.
  if (reported.ignored || !reported.message) return;
  await notifyCoordinator(reported.coordinator, reported.message, task.id);
}

/**
 * Envoie `text` au délégué, attend la fin de son tour et rend son contrat. Une précision de la coordinatrice reçue
 * pendant le tour le prolonge : glissée dans la réponse, ou partie à sa suite, c’est la fin de ce dernier tour qui
 * fait le rapport.
 */
async function runTurn(task: ClaimedTask, conversation: string, text: string) {
  const done = waitForTurn(conversation);
  listening.set(task.id, conversation);
  try {
    await useAgents.getState().send(conversation, { text, attachments: [], contexts: [] });
    let turn = await done;
    for (;;) {
      const last = useAgents.getState().loaded[conversation]?.turns.at(-1);
      if (last?.status !== "running" || last.id === turn.id) break;
      turn = await waitForTurn(conversation);
    }
    listening.delete(task.id);
    // Une précision restée dans la file (tour arrêté ou en erreur) n’a plus de tour à suivre.
    const store = useAgents.getState();
    for (const item of store.runtime[conversation]?.queued ?? [])
      if (item.id.startsWith(extraId(task.id))) store.unqueue(conversation, item.id);
    const { contract, message } = contractOf(turn);
    await reportTask(task, contract, message);
  } finally {
    listening.delete(task.id);
  }
}

async function startTask(task: ClaimedTask) {
  const store = useAgents.getState();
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
  await invoke("agents.tasks.attach", { id: task.id, conversation: conversation.id });
  await runTurn(task, conversation.id, `${task.goal}\n\n${RETURN_CONTRACT}`);
}

/**
 * Reprend la tâche d’un délégué coupé : son tour arrêté avait-il fini (contrat lisible) ? Son contrat part tel quel.
 * Sinon il reçoit le message de reprise. Sa conversation absente ou archivée : la tâche est rendue en échec.
 */
async function resumeTask(task: ClaimedTask) {
  const id = task.conversation ?? "";
  await useAgents.getState().ensureLoaded(id);
  const conversation = useAgents.getState().loaded[id];
  if (!conversation || conversation.archived) {
    await reportTask(
      task,
      { status: "failed", summary: "La conversation du délégué a été archivée ou supprimée." },
      "",
    );
    return;
  }
  const last = conversation.turns.at(-1);
  const finished = last && last.status === "done" ? lastAssistantText(last) : "";
  const contract = finished ? readContract(finished) : undefined;
  if (contract && contract.status !== "failed") {
    await reportTask(task, contract, finished);
    return;
  }
  const extra = task.message ? `\n\n${task.message}` : "";
  await runTurn(task, id, `${RESUME_MESSAGE}${extra}\n\n${RETURN_CONTRACT}`);
}

/** Relance le délégué dans sa conversation, qui garde son contexte, avec la consigne de la coordinatrice. */
async function continueTask(task: ClaimedTask) {
  const id = task.conversation ?? "";
  await useAgents.getState().ensureLoaded(id);
  const conversation = useAgents.getState().loaded[id];
  if (!conversation || conversation.archived) {
    await reportTask(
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
  await runTurn(task, id, `${text}\n\n${RETURN_CONTRACT}`);
}

/**
 * Exécute une action de la coordinatrice sur la conversation de son délégué. Une précision arrivée quand son tour
 * vient de finir revient à Rust, qui relance le délégué avec elle.
 */
async function runAction(task: ClaimedTask) {
  const conversation = task.conversation ?? "";
  const store = useAgents.getState();
  if (task.launch === "message") {
    if (listening.get(task.id) !== conversation) {
      await invoke("agents.tasks.defer", { id: task.id, text: task.message ?? "" });
      return;
    }
    await store.send(
      conversation,
      { text: `${task.message ?? ""}\n\n${RETURN_CONTRACT}`, attachments: [], contexts: [] },
      { now: true, keepReply: true, messageId: `${extraId(task.id)}${Date.now()}` },
    );
    return;
  }
  await store.ensureLoaded(conversation);
  if (!useAgents.getState().loaded[conversation]) return;
  if (task.launch === "stop") await store.cancel(conversation);
  else if (!useAgents.getState().loaded[conversation]?.archived) await store.archive(conversation);
}

async function runTask(task: ClaimedTask) {
  if (running.has(task.id)) return;
  running.add(task.id);
  try {
    if (task.launch === "report") await notifyCoordinator(task.coordinator, task.message ?? "", task.id);
    else if (task.launch === "resume") await resumeTask(task);
    else if (task.launch === "continue") await continueTask(task);
    else await startTask(task);
  } finally {
    running.delete(task.id);
  }
}

const ACTIONS = new Set(["message", "stop", "archive"]);

/**
 * Lance les tâches prêtes et reprend les tâches interrompues de cette interface. Les sessions du chargement précédent
 * sont fermées d’abord : leurs tâches passent « interrompues » et repartent ici.
 */
export async function runReadyTasks() {
  await releaseOrphans();
  const claimed = await invoke<ClaimedTask[] | null>("agents.tasks.claim", {
    owner: INTERFACE_ID,
    busy: [...running],
    listening: [...listening.keys()],
  });
  // Les actions de la coordinatrice d’abord, dans l’ordre (arrêt, puis archivage) ; puis les tâches.
  const tasks: ClaimedTask[] = [];
  for (const task of claimed ?? []) {
    if (ACTIONS.has(task.launch ?? "")) await runAction(task).catch(() => undefined);
    else tasks.push(task);
  }
  await Promise.all(tasks.map((task) => runTask(task).catch(() => undefined)));
}

let bound = false;

export function bindDelegation() {
  if (bound) return;
  bound = true;
  // Une conversation ouverte par l’utilisateur devient coordinatrice à son premier `alfred delegate`.
  onNativeEvent("agent:coordinator", (payload) => {
    const conversation = (payload as { conversation?: string } | null)?.conversation;
    if (conversation && useAgents.getState().loaded[conversation])
      useAgents.getState().update(conversation, { coordinator: true });
  });
  onNativeEvent("agent:tasks", () => void runReadyTasks().catch(() => undefined));
  onCoreCatchUp(runReadyTasks);
  void runReadyTasks().catch(() => undefined);
}

/** Désigne (ou non) la conversation comme coordinatrice : elle reçoit les outils de délégation. */
export async function setCoordinator(
  conversationId: string,
  on: boolean,
  maxMode: "complet" | "espace-de-travail" = "complet",
) {
  const conversation = useAgents.getState().loaded[conversationId];
  if (!conversation) return;
  await invoke("agents.coordinator.set", { conversation: conversationId, on, cwd: conversation.cwd, maxMode });
  useAgents.getState().update(conversationId, { coordinator: on || undefined });
}

/** La coordinatrice est arrêtée ou archivée : ses tâches non finies sont annulées et ses délégués arrêtés. */
export async function stopDelegates(coordinatorId: string) {
  let running: string[] | null;
  try {
    running = await invoke<string[] | null>("agents.tasks.stop", { coordinator: coordinatorId });
  } catch (error) {
    // Un arrêt refusé ne passe pas pour « aucun délégué » : ils tournent encore, l’utilisateur le sait.
    notify({ title: messages().agent.list.delegatesNotStopped, description: errorMessage(error), tone: "error" });
    return;
  }
  for (const conversation of running ?? [])
    await useAgents
      .getState()
      .cancel(conversation)
      .catch(() => undefined);
}
