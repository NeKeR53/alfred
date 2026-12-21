/**
 * Travail des agents suivi pour la pastille : tant qu’un agent travaille, elle reste affichée et dit où il en est,
 * l’étape de son plan quand il en a un. La coquille connaît les tours et les plans ; le cœur tient la pastille
 * (`pill.work`, `src-tauri/src/pill/activities.rs`).
 *
 * - Seule l’interface qui fait tourner la conversation parle (`runsHere`).
 * - Un délégué se montre dans l’activité de sa coordinatrice ; un agent dans son fil a la sienne.
 * - Une conversation que l’utilisateur regarde n’est pas doublée dans la pastille.
 * - Rien ne part si rien n’a changé : un flux de réponse modifie le store à chaque fragment, la pastille non.
 */
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";
import type { Conversation, ConversationRuntime, PlanStep } from "../agent/model";
import { isViewed, useAgents } from "../agent/store";
import { runsHere } from "../automations/agentRuns";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/store";

/** Limites du cœur (`MAX_LABEL`, `MAX_DETAIL`) : plus long, il refuse. */
const MAX_LABEL = 40;
const MAX_DETAIL = 70;

export interface WorkStep {
  label: string;
  detail?: string;
  /** Part des étapes faites, de 0 à 1 ; absente sans plan. */
  progress?: number;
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
  return {
    label: text && fits(label, MAX_LABEL) ? label : messages().pill.work.step(position, plan.length),
    ...(text && fits(text, MAX_DETAIL) ? { detail: text } : {}),
    progress: plan.filter((step) => step.status === "completed").length / plan.length,
  };
}

function agentOf(conversation: Conversation) {
  const id = conversation.agent ?? ALFRED_AGENT;
  const known = knownAgents(rosterStore.useStore.getState().data).find((agent) => agent.id === id);
  return { id, name: known?.name ?? (id === ALFRED_AGENT ? "Alfred" : id) };
}

function stepOf(conversation: Conversation, runtime: ConversationRuntime | undefined, name: string): WorkStep {
  const plan = runtime?.planLive && conversation.plan?.length ? planStep(conversation.plan) : null;
  if (plan) return plan;
  const works = messages().pill.work.works(name);
  return { label: fits(works, MAX_LABEL) ? works : messages().pill.work.works("Alfred") };
}

/** Ce que le cœur sait de chaque conversation au travail. */
const known = new Map<string, string>();
/** Les envois d’une conversation partent l’un après l’autre : sa fin n’arrive jamais avant son début. */
const sending = new Map<string, Promise<void>>();

function send(id: string, payload: Record<string, unknown>) {
  const next = (sending.get(id) ?? Promise.resolve())
    .then(() => invoke<void>("pill.work", payload))
    .catch((error: unknown) => console.warn("Travail non montré dans la pastille :", error));
  sending.set(id, next);
  void next.finally(() => {
    if (sending.get(id) === next) sending.delete(id);
  });
}

/** Compare chaque conversation au travail à ce que le cœur sait, et n’envoie que les changements. */
export function syncWork() {
  const { loaded, runtime } = useAgents.getState();
  const active = new Set<string>();
  for (const [id, state] of Object.entries(runtime)) {
    if (state.status === "idle") continue;
    const conversation = loaded[id];
    if (!conversation || !runsHere(id)) continue;
    // Un passage d’automatisation a déjà son activité, tenue par le cœur.
    if (conversation.automation) continue;
    const fromPill = conversation.turns.at(-1)?.id.startsWith("pill-") === true;
    if (!fromPill && isViewed(id) && document.hasFocus()) continue;
    active.add(id);
    const worker = agentOf(conversation);
    const payload = {
      conversation: id,
      worker,
      step: stepOf(conversation, state, worker.name),
      ...(conversation.parent ? { coordinator: conversation.parent } : {}),
      ...(fromPill ? { pill: true } : {}),
    };
    const key = JSON.stringify(payload);
    if (known.get(id) === key) continue;
    known.set(id, key);
    send(id, payload);
  }
  for (const [id, key] of known) {
    if (active.has(id)) continue;
    known.delete(id);
    const { step: _step, ...rest } = JSON.parse(key) as Record<string, unknown>;
    send(id, rest);
  }
}

/** Suit les conversations de cette interface ; rend de quoi arrêter. */
export function bindWork() {
  let last: { loaded: unknown; runtime: unknown } = { loaded: null, runtime: null };
  const stop = useAgents.subscribe(({ loaded, runtime }) => {
    if (loaded === last.loaded && runtime === last.runtime) return;
    last = { loaded, runtime };
    syncWork();
  });
  // Quitter la fenêtre d’Alfred pendant un travail le montre dans la pastille ; y revenir le retire.
  window.addEventListener("focus", syncWork);
  window.addEventListener("blur", syncWork);
  return () => {
    stop();
    window.removeEventListener("focus", syncWork);
    window.removeEventListener("blur", syncWork);
    known.clear();
  };
}
