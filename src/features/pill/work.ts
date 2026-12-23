/**
 * Travail des agents suivi pour la pastille : tant qu’un agent travaille, elle reste affichée et dit où il en est,
 * l’étape de son plan quand il en a un. La coquille connaît les tours et les plans ; le cœur tient la pastille
 * (`pill.work`, `src-tauri/src/pill/activities.rs`).
 *
 * - Seule la fenêtre principale parle : elle fait tourner les conversations, les autres en ont une copie.
 * - Un délégué se montre dans l’activité de sa coordinatrice ; un agent dans son fil a la sienne.
 * - Une conversation que l’utilisateur regarde, ou un passage d’automatisation (il a son activité), n’ouvre pas
 *   d’activité (`quiet`) : elle compte parmi les tâches en cours de son agent (AP-50).
 * - Rien ne part si rien n’a changé : un flux de réponse modifie le store à chaque fragment, la pastille non.
 */
import { messages } from "../../i18n";
import { invoke, onNativeEvent } from "../../lib/native";
import { useShell } from "../../shell/store";
import { actionOf, isAgentConversation, noteDeclared } from "../agent/agentLabel";
import { workAgent } from "../agent/backgroundWork";
import type { PlanStep } from "../agent/harness";
import { AUTOMATION_TURN, type Conversation, type ConversationRuntime, PILL_TURN, requestTurn } from "../agent/model";
import { isViewed, useAgents } from "../agent/store";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/store";
import { asView } from "./activities";

/** Limites du cœur (`MAX_LABEL`, `MAX_DETAIL`) : plus long, il refuse. */
const MAX_LABEL = 40;
const MAX_DETAIL = 70;

export interface WorkStep {
  label: string;
  detail?: string;
  /** Part des étapes faites, de 0 à 1 ; absente sans plan. */
  progress?: number;
  /** Le plan entier : la carte de l’agent le montre (AP-130). */
  plan?: PlanStep[];
}

/** Longueur comptée comme le cœur : en caractères, pas en unités UTF-16. */
const fits = (text: string, max: number) => [...text].length <= max && !text.includes("\n");

/** L’étape en cours en mots, sans rien couper : trop longue, elle devient « Étape 2 sur 4 ». */
export function planStep(plan: readonly PlanStep[]): WorkStep | null {
  const active = plan.findIndex((step) => step.status === "inProgress");
  const index = active >= 0 ? active : plan.findIndex((step) => step.status !== "completed");
  const current = plan[index];
  if (!current) return null;
  const position = index + 1;
  const text = current.text.trim();
  const label = `${position}/${plan.length} · ${text}`;
  const whole = text !== "" && fits(label, MAX_LABEL);
  return {
    label: whole ? label : messages().pill.work.step(position, plan.length),
    // Déjà dans le libellé, l’étape n’est pas répétée dessous.
    ...(!whole && text && fits(text, MAX_DETAIL) ? { detail: text } : {}),
    progress: plan.filter((step) => step.status === "completed").length / plan.length,
    plan: plan.map(({ text, status }) => ({ text, status })),
  };
}

/** Titre d’une tâche, au plus (`MAX_TITLE` du cœur). */
const MAX_TITLE = 120;

const firstLine = (text: string) => {
  const line = text.trim().split("\n", 1)[0] ?? "";
  return [...line].length > MAX_TITLE ? `${[...line].slice(0, MAX_TITLE - 1).join("")}…` : line;
};

/**
 * Ce que l’agent fait là : `title`, montré à la suite de son nom (AP-121) ; `asked`, la demande, jamais montrée : Alfred
 * la lit pour répondre à « que fait Mails ? » (`alfred agents`).
 */
function taskOf(conversation: Conversation, name: string): Pick<WorkPayload, "title" | "asked"> {
  const title = firstLine(
    isAgentConversation(conversation) ? (actionOf(conversation, name) ?? "") : conversation.title,
  );
  const asked = firstLine(requestTurn(conversation.turns)?.user.text ?? "");
  return { ...(title ? { title } : {}), ...(asked && asked !== title ? { asked } : {}) };
}

function agentOf(conversation: Conversation) {
  const id = workAgent(useAgents.getState().headers, conversation);
  const known = knownAgents(rosterStore.useStore.getState().data).find((agent) => agent.id === id);
  return {
    id,
    name: known?.name ?? (id === ALFRED_AGENT ? "Alfred" : id),
    ...(known?.icon ? { icon: known.icon } : {}),
  };
}

function stepOf(conversation: Conversation, runtime: ConversationRuntime | undefined, name: string): WorkStep {
  const plan = runtime?.planLive && conversation.plan?.length ? planStep(conversation.plan) : null;
  if (plan) return plan;
  const works = messages().pill.work.works(name);
  return { label: fits(works, MAX_LABEL) ? works : messages().pill.work.works("Alfred") };
}

interface WorkPayload {
  conversation: string;
  /** `icon` : celle du menu, pour que son avatar la porte dès qu’il paraît (AP-52). */
  worker: { id: string; name: string; icon?: string };
  /** Absente : l’agent a fini. */
  step?: WorkStep;
  coordinator?: string;
  /** Demande de la pastille : son plan se montre pendant la réflexion. */
  pill?: true;
  /** L’action, pour la liste des tâches de l’agent. */
  title?: string;
  /** La demande qui l’a lancée, pour Alfred seul. */
  asked?: string;
  /** Déjà montrée ailleurs : une tâche de l’agent, sans activité. */
  quiet?: true;
}

/** Ce que le cœur sait, ou va savoir, de chaque conversation au travail. */
const known = new Map<string, { payload: WorkPayload; key: string }>();
/** Ce qui attend l’envoi en cours d’une conversation : un envoi à la fois, dans l’ordre. */
const waiting = new Map<string, WorkPayload[]>();

const sameWork = (a: WorkPayload, b: WorkPayload) =>
  a.coordinator === b.coordinator && a.pill === b.pill && a.worker.id === b.worker.id;

async function drain(id: string, queue: WorkPayload[]) {
  for (let payload = queue.shift(); payload; payload = queue.shift()) {
    try {
      await invoke<void>("pill.work", { ...payload });
    } catch (error) {
      console.warn("Travail non montré dans la pastille :", error);
    }
  }
  waiting.delete(id);
}

/**
 * Les envois d’une conversation partent l’un après l’autre : sa fin n’arrive jamais avant son début. Un cœur lent ne
 * reçoit que la dernière étape connue, pas toutes celles passées entre-temps.
 */
function send(payload: WorkPayload) {
  const id = payload.conversation;
  const queue = waiting.get(id);
  if (!queue) {
    const started = [payload];
    waiting.set(id, started);
    void drain(id, started);
    return;
  }
  const last = queue.at(-1);
  if (last?.step && payload.step && sameWork(last, payload)) queue[queue.length - 1] = payload;
  else queue.push(payload);
}

function sendEnd({ step: _step, ...payload }: WorkPayload) {
  send(payload);
}

/** Le travail d’une conversation à montrer, ou `null`. */
function workOf(id: string, conversation: Conversation, state: ConversationRuntime): WorkPayload | null {
  const last = conversation.turns.at(-1);
  const turn = last?.id;
  // Une mission menée dans le fil (AP-46) se montre dans l’activité de celui qui l’a confiée.
  const coordinator = conversation.parent ?? last?.user?.mission?.coordinator;
  const fromPill = turn?.startsWith(PILL_TURN) === true;
  // Un passage d’automatisation a déjà son activité, tenue par le cœur.
  const quiet = turn?.startsWith(AUTOMATION_TURN) || (!fromPill && isViewed(id) && document.hasFocus());
  const worker = agentOf(conversation);
  return {
    conversation: id,
    worker,
    step: stepOf(conversation, state, worker.name),
    ...(coordinator ? { coordinator } : {}),
    ...(fromPill ? { pill: true } : {}),
    ...taskOf(conversation, worker.name),
    ...(quiet ? { quiet: true } : {}),
  };
}

/** Compare chaque conversation au travail à ce que le cœur sait, et n’envoie que les changements. */
export function syncWork() {
  const { loaded, runtime } = useAgents.getState();
  const active = new Set<string>();
  for (const [id, state] of Object.entries(runtime)) {
    const conversation = state.status === "idle" ? undefined : loaded[id];
    const payload = conversation ? workOf(id, conversation, state) : null;
    if (!payload) continue;
    active.add(id);
    const key = JSON.stringify(payload);
    const before = known.get(id);
    if (before?.key === key) continue;
    // Un autre travail dans la même conversation (la demande de la pastille est finie, un message suit) : le premier
    // se ferme d’abord, sinon son plan resterait.
    if (before && !sameWork(before.payload, payload)) sendEnd(before.payload);
    known.set(id, { payload, key });
    send(payload);
  }
  for (const [id, { payload }] of known) {
    if (active.has(id)) continue;
    known.delete(id);
    sendEnd(payload);
  }
}

/** Le fil regardé, tel que dit au cœur ; vide si l’utilisateur n’en regarde aucun. */
let read = "";
let viewed: string | undefined;

/** Le cœur sait quel fil est sous ses yeux : ce qui y arrive ne passe pas en plus par la pastille (AP-116). */
function leave(next?: string) {
  if (viewed && viewed !== next)
    invoke<unknown>("pill.left", { conversation: viewed }).catch((error: unknown) =>
      console.warn("Fil quitté non dit à la pastille :", error),
    );
  viewed = next;
}

/** Un fil regardé n’a plus de nouvelle à annoncer : l’anneau plein de l’icône s’éteint (AP-103). */
function syncSeen() {
  const { activeId, loaded, headers } = useAgents.getState();
  const conversation = activeId && document.hasFocus() && isViewed(activeId) ? loaded[activeId] : undefined;
  // Un tour de plus dans le fil regardé est lu aussi.
  const now = conversation ? `${conversation.id}:${conversation.turns.length}` : "";
  if (now === read) return;
  read = now;
  leave(conversation?.id);
  if (!conversation) return;
  const agent = workAgent(headers, conversation);
  invoke<unknown>("pill.seen", { conversation: conversation.id, agent }).catch((error: unknown) =>
    console.warn("Fil lu non dit à la pastille :", error),
  );
}

function sync() {
  syncWork();
  syncSeen();
}

/** Le cœur nomme une tâche sans titre par l’activité que l’agent déclare : les notifications la disent aussi. */
function keepDeclared(payload: unknown) {
  for (const { tasks = [] } of asView(payload)?.workers ?? [])
    for (const task of tasks) if (task.title) noteDeclared(task.conversation, task.title, task.startedAt);
}

/** Suit les conversations de cette fenêtre ; rend de quoi arrêter. */
export function bindWork() {
  const stopDeclared = onNativeEvent("pill:activities", keepDeclared);
  const stopAgents = useAgents.subscribe((state, before) => {
    if (state.loaded !== before.loaded || state.runtime !== before.runtime || state.activeId !== before.activeId)
      sync();
  });
  // Changer de page, ou quitter la fenêtre d’Alfred, montre le travail dans la pastille ; y revenir le retire.
  const stopShell = useShell.subscribe(sync);
  window.addEventListener("focus", sync);
  window.addEventListener("blur", sync);
  sync();
  return () => {
    stopDeclared();
    stopAgents();
    stopShell();
    window.removeEventListener("focus", sync);
    window.removeEventListener("blur", sync);
    known.clear();
    leave();
    read = "";
  };
}
