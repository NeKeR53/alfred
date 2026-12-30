/**
 * Appel unique au modèle depuis une page ou une fonction : une consigne et un contexte entrent, un objet conforme à
 * un schéma JSON sort, en un tour. Il passe par le modèle réglé pour les pages (Réglages → Agent, « Dans les pages »,
 * par défaut celui de l’agent), dans une session sans outil qui n’est pas gardée dans l’historique du CLI. La réponse
 * est validée ; si elle est invalide, le modèle est relancé une fois avec la liste des écarts. Un modèle des pages qui
 * ne répond pas cède la place à celui de l’agent, et le journal le dit.
 */

import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { extractJson, validateSchema } from "../../lib/jsonSchema";
import { AlfredError } from "../../lib/native";
import { useShell } from "../../shell/store";
import { secretRefused } from "../aiModels/api";
import { core } from "./core";
import { createSession } from "./harness/native";
import type { HarnessEvent, HarnessSession, Provider } from "./harness/types";
import { moduleOf, moduleRule } from "./moduleModel";
import { modelSummary, moduleModelOf, type PageModel, resolvePageModel, sameModel } from "./pageModel";
import { useAgentPreferences } from "./panel/agentPreferences";
import { useAgents } from "./store";

export interface OneShotRequest {
  instruction: string;
  context?: unknown;
  schema: Record<string, unknown>;
}

const MAX_CONTEXT_CHARACTERS = 120_000;
const SCHEMA_ERROR = "La réponse du modèle ne respecte pas le schéma demandé.";
const TIMEOUT_MS = 180_000;

function prompt(request: OneShotRequest, correction?: string): string {
  const context =
    request.context === undefined || request.context === null
      ? ""
      : typeof request.context === "string"
        ? request.context
        : JSON.stringify(request.context, null, 2);
  return [
    "Tu réponds à un appel unique depuis une application. Réponds uniquement par un objet JSON conforme au schéma, sans aucun texte autour, sans bloc de code.",
    `Consigne :\n${request.instruction}`,
    context ? `Contexte :\n${context.slice(0, MAX_CONTEXT_CHARACTERS)}` : "",
    `Schéma JSON de la réponse :\n${JSON.stringify(request.schema)}`,
    correction ? `Ta réponse précédente était invalide :\n${correction}\nCorrige-la.` : "",
  ]
    .filter(Boolean)
    .join("\n\n");
}

/**
 * Un tour dans une session sans outil ; renvoie le texte de la réponse et, avec un schéma, le résultat structuré du
 * harnais.
 */
async function turn(
  provider: Provider,
  model: string | undefined,
  effort: string | undefined,
  cwd: string,
  schema: Record<string, unknown> | undefined,
  text: string,
  timeoutMs = TIMEOUT_MS,
  module?: string,
  signal?: AbortSignal,
): Promise<{ answer: string; structured: unknown }> {
  let answer = "";
  let structured: unknown;
  let failure: string | undefined;
  let finish: () => void = () => undefined;
  const done = new Promise<void>((resolve) => {
    finish = resolve;
  });
  const pieces = new Map<string, string>();
  const onEvent = (event: HarnessEvent) => {
    if (event.type === "message") {
      pieces.set(event.itemId, event.replace ? event.content : (pieces.get(event.itemId) ?? "") + event.content);
      answer = [...pieces.values()].join("");
    } else if (event.type === "error") failure = event.message;
    else if (event.type === "status" && (event.status === "idle" || event.status === "closed")) finish();
  };
  const common = { cwd, model, effort, autonomy: "strict" as const, onEvent };
  let session: HarnessSession | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    signal?.throwIfAborted();
    session = await createSession({
      ...common,
      provider,
      oneShot: true,
      // Le cœur vérifie qu’un module secret n’est appelé que sur un modèle secret.
      ...(module ? { module } : {}),
      ...(schema ? { outputSchema: schema } : {}),
      onStructuredResult: (value) => {
        structured = value;
      },
    });
    signal?.throwIfAborted();
    // Annulé par l’appelant : le tour s’arrête et la session se ferme.
    const cancelled = new Promise<never>((_, reject) =>
      signal?.addEventListener("abort", () => reject(signal.reason), { once: true }),
    );
    await Promise.race([session.send(text), cancelled]);
    await Promise.race([
      done,
      cancelled,
      new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new AlfredError({ message: "Le modèle n’a pas répondu à temps." })), timeoutMs);
      }),
    ]);
  } finally {
    clearTimeout(timer);
    await session?.close().catch(() => undefined);
  }
  if (failure) throw new AlfredError({ message: failure });
  return { answer, structured };
}

async function ask(
  provider: Provider,
  model: string | undefined,
  effort: string | undefined,
  cwd: string,
  request: OneShotRequest,
  text: string,
  module: string,
  signal?: AbortSignal,
) {
  const schema = request.schema;
  const { answer, structured } = await turn(provider, model, effort, cwd, schema, text, TIMEOUT_MS, module, signal);
  return structured !== undefined ? structured : extractJson(answer);
}

/**
 * Appel texte au modèle donné, sans outil ni historique : une consigne entre, la réponse sort telle quelle. Sert au
 * nommage des conversations.
 */
export async function complete(
  prompt: string,
  selection: { provider: Provider; model?: string; effort?: string },
  timeoutMs = TIMEOUT_MS,
): Promise<string> {
  const cwd = useShell.getState().snapshot?.path ?? "";
  const { answer } = await turn(
    selection.provider,
    selection.model,
    selection.effort,
    cwd,
    undefined,
    prompt,
    timeoutMs,
  );
  return answer;
}

/** Réponse validée du modèle donné, avec au plus une relance sur les écarts. */
async function structuredAnswer(
  selection: PageModel,
  cwd: string,
  request: OneShotRequest,
  module: string,
  signal?: AbortSignal,
): Promise<unknown> {
  const { provider, model, effort } = selection;
  // Une réponse sans JSON lisible est un écart comme un autre : elle a droit à la même relance.
  const attempt = async (text: string): Promise<{ value: unknown; errors: string[] }> => {
    try {
      const answer = await ask(provider, model, effort, cwd, request, text, module, signal);
      return { value: answer, errors: validateSchema(answer, request.schema) };
    } catch (error) {
      if (error instanceof Error && /JSON lisible/.test(error.message))
        return { value: undefined, errors: [error.message] };
      throw error;
    }
  };
  let { value, errors } = await attempt(prompt(request));
  if (errors.length) {
    // Une seule relance : au-delà, c’est le schéma ou la consigne qu’il faut revoir.
    ({ value, errors } = await attempt(prompt(request, errors.slice(0, 20).join("\n"))));
  }
  if (errors.length) throw new AlfredError({ message: SCHEMA_ERROR, detail: errors });
  return value;
}

/** `alfred` : le modèle de l’agent Alfred, et non celui des pages (la suite d’une réunion, AP-147). */
export async function oneShot(
  request: OneShotRequest,
  caller: string,
  module = moduleOf(caller),
  alfred = false,
  signal?: AbortSignal,
): Promise<unknown> {
  if (typeof request.instruction !== "string" || !request.instruction.trim())
    throw new AlfredError({ message: "L’appel unique demande une consigne (`instruction`)." });
  if (!request.schema || typeof request.schema !== "object")
    throw new AlfredError({ message: "L’appel unique demande le schéma JSON de la réponse (`schema`)." });
  // Lit les réglages au besoin ; le modèle des pages sert quand rien n’est réglé pour le module.
  const { agent } = await resolvePageModel();
  // Le modèle réglé pour le module de l’appelant, sinon celui des pages ; un module secret n’a que des modèles secrets.
  const rule = await moduleRule(module);
  // Un module secret n’a que des modèles secrets : celui d’Alfred ne sert que s’il en est un.
  const page: PageModel =
    alfred && (!rule.allow || rule.allow(agent))
      ? agent
      : moduleModelOf(useAgents.getState().defaults, useAgentPreferences.getState().values.pageModel, rule);
  let used: PageModel = page;
  let fallback = page.fallback;
  const cwd = useShell.getState().snapshot?.path ?? "";
  const started = performance.now();
  const record = (ok: boolean, summary: string) =>
    core
      .journalRecord({
        kind: "ai",
        subject: caller,
        ok,
        durationMs: Math.round(performance.now() - started),
        summary: fallback ? `${summary} (${fallback})` : summary,
        detail: {
          provider: used.provider,
          model: used.model ?? null,
          ...(used.effort ? { effort: used.effort } : {}),
          ...(fallback ? { fallback } : {}),
          instruction: request.instruction.slice(0, 500),
        },
      })
      .catch(() => undefined);
  try {
    // Refusé avant tout lancement ; le cœur le refuserait aussi. Le refus est inscrit au journal.
    if (rule.allow && !rule.allow(page))
      throw secretRefused(module, `${modelSummary(page)} n’est pas un modèle secret.`);
    let value: unknown;
    try {
      value = await structuredAnswer(page, cwd, request, module, signal);
    } catch (error) {
      signal?.throwIfAborted();
      // Le modèle réglé pour les pages ne répond pas (CLI en échec, délai dépassé) : celui de l’agent prend le relais.
      // Une réponse hors schéma n’est pas un silence : elle ne change pas de modèle.
      const silent = !(error instanceof Error && error.message === SCHEMA_ERROR);
      // Un module secret ne se rabat que sur un modèle secret.
      if (!silent || page.fallback || sameModel(page, agent) || (rule.allow && !rule.allow(agent))) throw error;
      fallback = messages().agent.journal.pageModelSilent(modelSummary(page), errorMessage(error), modelSummary(agent));
      used = agent;
      value = await structuredAnswer(agent, cwd, request, module, signal);
    }
    void record(true, messages().agent.journal.oneShot(modelSummary(used)));
    return value;
  } catch (error) {
    // Annulé : ce n’est pas une panne.
    signal?.throwIfAborted();
    void record(false, messages().agent.journal.oneShotFailed(modelSummary(used), errorMessage(error)));
    throw error;
  }
}
