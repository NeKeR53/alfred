/**
 * Exécute les fonctions de l’espace. Chaque module a son cadre invisible, isolé comme une page : la fonction y est
 * chargée à la demande et parle à Alfred par le même pont. Pages, agents, webhooks et planification passent tous
 * par `callFunction`.
 */
import { messages } from "../i18n";
import { errorMessage } from "../lib/errors";
import { AlfredError } from "../lib/native";
import { ALFRED_MESSAGE, type FrameMessage, isFrameMessage } from "../sdk/protocol";
import { deskCore } from "./core/desk";
import { pagesCore } from "./core/pages";
import { inExampleMode } from "./examples";
import { handleFrameRequest } from "./frameBridge";
import type { FrameIdentity } from "./frameIdentity";
import { frameKey } from "./frameKeys";
import { frameServices } from "./frameServices";
import { createStateHub, RENEW_EVERY_MS, type StateRead } from "./sharedStates";
import { useShell } from "./store";

interface Host {
  frame: HTMLIFrameElement;
  passage: string | undefined;
  ready: Promise<void>;
  pending: Map<string, { resolve: (value: unknown) => void; reject: (error: Error) => void }>;
  /** Ferme le cadre : les appels qui l’attendent, ou qui attendent sa réponse, échouent avec `error`. */
  close: (error: Error) => void;
}

const hosts = new Map<string, Host>();
const CALL_TIMEOUT_MS = 120_000;
/** Un cadre qui ne se charge pas rend la main : l’appel échoue, et le suivant recrée le cadre. */
export const HOST_READY_MS = 30_000;
const MAX_ACTIVE_CALLS = 40;
let active = 0;
let sequence = 0;

/**
 * Comptes qu’une page passe aux fonctions du module `module` : ceux de ses besoins, nommés comme la fonction les
 * appelle. Pour une fonction de son propre module, tels quels (`jira`, `dep/jira`) ; pour une fonction d’un module
 * dont elle dépend, ceux qu’elle a choisis pour ses besoins (`dep/jira` devient `jira`).
 */
export function accountsFor(
  module: string,
  caller: string,
  accounts: Record<string, string> | undefined,
): Record<string, string> {
  const chosen: Record<string, string> = {};
  for (const [need, instance] of Object.entries(accounts ?? {})) {
    if (module === caller) chosen[need] = instance;
    else if (need.startsWith(`${module}/`)) chosen[need.slice(module.length + 1)] = instance;
  }
  return chosen;
}

/**
 * `examples` : cadre à part, dont tout ce que demandent les fonctions reste en mode « données d’exemple ».
 * `accounts` : comptes de la page qui appelle ; un cadre par jeu de comptes, pour que `client(besoin)` vise d’office
 * le compte de la page.
 * `passage` : une écoute « En continu » a son cadre (A-35). Coupée, elle le ferme sans toucher aux autres appels.
 */
function createHost(module: string, examples: boolean, accounts: Record<string, string>, passage?: string): Host {
  const { info, theme, revision } = useShell.getState();
  if (!info) throw new AlfredError({ message: messages().shell.functions.notStarted });
  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  frame.hidden = true;
  // Le cadre ne reçoit son adresse qu’avec la clé de son module : sans elle, il ne charge aucune fonction.
  const keyed = frameKey(module).then((key) => {
    frame.src = `${deskCore.frameBase(info.pageBase)}/host/functions?${new URLSearchParams({ module, key, theme, v: String(revision) })}`;
  });
  const identity: FrameIdentity = {
    kind: "function",
    module,
    reference: `${module}/*`,
    ...(Object.keys(accounts).length > 0 ? { accounts } : {}),
    ...(examples ? { examples: true } : {}),
    ...(passage ? { passage } : {}),
  };
  let markReady: () => void = () => undefined;
  let failReady: (error: Error) => void = () => undefined;
  let loading: ReturnType<typeof setTimeout> | undefined;
  const key = hostKey(module, examples, accounts, passage);
  const host: Host = {
    frame,
    passage,
    pending: new Map(),
    close: (error) => {
      clearTimeout(loading);
      if (hosts.get(key) === host) hosts.delete(key);
      window.removeEventListener("message", listen);
      frame.remove();
      failReady(error);
      for (const settle of host.pending.values()) settle.reject(error);
      host.pending.clear();
    },
    ready: Promise.all([
      keyed,
      new Promise<void>((resolve, reject) => {
        markReady = resolve;
        failReady = reject;
      }),
    ]).then(() => clearTimeout(loading)),
  };
  const post = (message: FrameMessage) => frame.contentWindow?.postMessage(message, "*");
  const listen = (event: MessageEvent) => {
    if (event.source !== frame.contentWindow || !isFrameMessage(event.data)) return;
    const message = event.data;
    if (message.kind === "event") {
      if (message.name === "ready") markReady();
      if (message.name === "result") {
        const result = message.payload as {
          callId: string;
          output?: unknown;
          error?: { message: string; detail?: unknown };
        };
        const settle = host.pending.get(result.callId);
        if (!settle) return;
        host.pending.delete(result.callId);
        if (result.error) settle.reject(new AlfredError(result.error));
        else settle.resolve(result.output ?? null);
      }
      return;
    }
    if (message.kind !== "request") return;
    handleFrameRequest(identity, message.method, (message.params ?? {}) as Record<string, unknown>).then(
      (result) => post({ alfred: ALFRED_MESSAGE, kind: "response", id: message.id, result }),
      (error: unknown) =>
        post({
          alfred: ALFRED_MESSAGE,
          kind: "response",
          id: message.id,
          error: {
            message: errorMessage(error),
            detail: (error as { detail?: unknown })?.detail,
          },
        }),
    );
  };
  window.addEventListener("message", listen);
  document.body.append(frame);
  // Clé refusée (Alfred redémarré, module invalide), cadre qui ne se charge pas : le prochain appel recrée le cadre.
  host.ready.catch((error: unknown) => host.close(error instanceof Error ? error : new Error(String(error))));
  loading = setTimeout(
    () => host.close(new AlfredError({ message: messages().shell.functions.notLoaded(module) })),
    HOST_READY_MS,
  );
  return host;
}

function hostKey(module: string, examples: boolean, accounts: Record<string, string>, passage?: string): string {
  const chosen = Object.entries(accounts)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([need, instance]) => `${need}=${instance}`)
    .join(",");
  return `${module}${examples ? "#exemples" : ""}${chosen ? `#${chosen}` : ""}${passage ? `#écoute:${passage}` : ""}`;
}

function hostFor(module: string, examples: boolean, accounts: Record<string, string>, passage?: string): Host {
  const key = hostKey(module, examples, accounts, passage);
  let host = hosts.get(key);
  if (!host) {
    host = createHost(module, examples, accounts, passage);
    hosts.set(key, host);
  }
  return host;
}

/** Ferme les cadres de fonctions : à appeler quand l’espace change ou se ferme. */
export function resetFunctionHosts() {
  stateHub.clear();
  runningByModule.clear();
  inflightReads.clear();
  for (const host of [...hosts.values()])
    host.close(new AlfredError({ message: messages().shell.functions.spaceClosed }));
  hosts.clear();
}

/** Le cœur coupe le passage d’une écoute : son cadre se ferme, et la fonction qui attendait s’arrête. */
export function cancelPassage(payload: unknown) {
  const passage = (payload as { passage?: unknown } | null)?.passage;
  if (typeof passage !== "string") return;
  for (const host of [...hosts.values()])
    if (host.passage === passage) host.close(new AlfredError({ message: messages().shell.functions.stopped }));
}

/**
 * États partagés : la page s’abonne (`useAlfredState`) au cœur, qui tient la valeur et dont le fournisseur rafraîchit
 * l’état ; voir `sharedStates.ts`, `src-tauri/src/functions/states.rs` et `state_refresh.rs`.
 */
export const stateHub = createStateHub<FrameIdentity>({
  get: (identity, request) => handleFrameRequest(identity, "states.get", { ...request }) as Promise<StateRead>,
  subscribe: async (identity, request) =>
    ((await handleFrameRequest(identity, "states.subscribe", { ...request })) as { id: string }).id,
  unsubscribe: (id) => pagesCore.statesUnsubscribe({ id }),
  renew: (ids) => pagesCore.statesRenew({ ids }),
  refresh: (identity, request) => handleFrameRequest(identity, "states.reload", { ...request }),
  revisit: (ids) => pagesCore.statesRevisit({ ids }),
});

// Les abonnements des pages ouvertes sont renouvelés : une coquille fermée laisse expirer les siens.
setInterval(() => void stateHub.renew(), RENEW_EVERY_MS);

/** Le cœur annonce des clés d’état ou d’entité changées : seuls les abonnements qui en dépendent se relisent. */
export function receiveStatesChanged(payload: unknown) {
  const keys = (payload as { keys?: unknown } | null)?.keys;
  if (Array.isArray(keys)) stateHub.changed(keys.filter((key): key is string => typeof key === "string"));
}

/** Des événements ont été perdus : les états affichés se relisent dans le cœur, sans requête. */
export const rereadStates = () => stateHub.reread();

/** JSON stable : clés d’objet triées. */
function stableJson(value: unknown): string {
  if (value === undefined || value === null || typeof value !== "object") return JSON.stringify(value ?? null);
  if (Array.isArray(value)) return `[${value.map(stableJson).join(",")}]`;
  return `{${Object.entries(value as Record<string, unknown>)
    .filter(([, field]) => field !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([name, field]) => `${JSON.stringify(name)}:${stableJson(field)}`)
    .join(",")}}`;
}

/** Lectures identiques en cours (fonction, entrée, comptes, mode exemple) : une seule exécution. */
const inflightReads = new Map<string, Promise<unknown>>();

/** Appels de fonctions en cours dans cette coquille, par module. */
const runningByModule = new Map<string, number>();

function track<T>(module: string, run: () => Promise<T>): Promise<T> {
  runningByModule.set(module, (runningByModule.get(module) ?? 0) + 1);
  return run().finally(() => {
    const left = (runningByModule.get(module) ?? 1) - 1;
    if (left > 0) runningByModule.set(module, left);
    else runningByModule.delete(module);
  });
}

/**
 * Appelle `module/fonction` avec `input`. Une lecture identique déjà en cours est rejointe. La sortie d’une fonction
 * TypeScript qui déclare un état ou une entité l’alimente (`states.feed`) ; le cœur alimente lui-même pour un script
 * et pour une fonction qu’il a demandée (`fed`). Une écriture fait ensuite relire les états qu’elle déclare changer
 * (`touches`), tous ceux de son module sans déclaration, et aucun si elle rend elle-même l’objet modifié (`entity`).
 */
export async function callFunction(
  reference: string,
  input: unknown,
  caller: string,
  examples = false,
  /** Comptes de la page qui appelle, par besoin du module de la fonction. */
  accounts: Record<string, string> = {},
  /**
   * `fed` : le cœur alimente les états. `passage` : l’écoute qui appelle (A-35). `quiet` : une planification
   * rapprochée, dont la réussite ne s’écrit pas au Journal.
   */
  options: { fed?: boolean; passage?: string; quiet?: boolean } = {},
): Promise<unknown> {
  const [module = ""] = reference.split("/");
  const { snapshot } = useShell.getState();
  const declared = snapshot?.functions.find((candidate) => candidate.reference === reference);
  const sample = examples || inExampleMode(snapshot, module);
  const typescript = (declared?.runtime ?? "ts") === "ts";
  const run = async () => {
    const output = await track(module, () =>
      executeFunction(reference, input, caller, examples, accounts, options.passage, options.quiet),
    );
    if (declared && typescript && !options.fed && (declared.state || declared.entity))
      await pagesCore
        .statesFeed({
          function: reference,
          input: input ?? {},
          accounts,
          examples: sample,
          output,
        })
        .catch((error: unknown) => console.warn(`États de « ${reference} » non mis à jour :`, error));
    return output;
  };
  if (declared?.effect === "read") {
    const key = stableJson([reference, input ?? {}, accounts, sample, options.passage]);
    const running = inflightReads.get(key);
    if (running) return running;
    const started = run().finally(() => inflightReads.delete(key));
    inflightReads.set(key, started);
    return started;
  }
  try {
    return await run();
  } finally {
    // Réussie ou non, l’écriture a pu changer le service : le fournisseur relit ses états suivis.
    if (declared && !declared.missing && !declared.entity && typescript)
      void pagesCore.statesWritten({ module, function: reference.split("/")[1] ?? "" }).catch(() => undefined);
  }
}

/**
 * Exécute `module/fonction` avec `input`. `caller` dit qui appelle (page, agent, webhook, planification) : il est
 * noté au journal avec la durée et l’erreur éventuelle. `examples` : l’appelant montre des données d’exemple ;
 * l’appel les suit aussi quand le module de la fonction est réglé en mode exemple.
 */
async function executeFunction(
  reference: string,
  input: unknown,
  caller: string,
  examples: boolean,
  accounts: Record<string, string>,
  passage?: string,
  quiet = false,
): Promise<unknown> {
  const [module, name] = reference.split("/");
  let { snapshot } = useShell.getState();
  let declared = snapshot?.functions.find((candidate) => candidate.reference === reference);
  // Une fonction déclarée à l’instant (un script gardé, la déclaration d’un agent) : l’espace est relu une fois.
  if (!declared && module && name) {
    await useShell
      .getState()
      .refresh()
      .catch((error: unknown) => console.warn("Espace non relu :", error));
    snapshot = useShell.getState().snapshot;
    declared = snapshot?.functions.find((candidate) => candidate.reference === reference);
  }
  const text = messages().shell.functions;
  if (!module || !name || !declared) throw new AlfredError({ message: text.notFound(reference) });
  const sample = examples || inExampleMode(snapshot, module);
  // Une fonction de connecteur en mode exemple n’est pas lancée : Alfred rend l’exemple le plus proche de l’entrée.
  if (sample && (declared.uses.clients ?? []).length > 0)
    return pagesCore.functionsExample({ function: reference, input, caller });
  if (declared.missing) throw new AlfredError({ message: text.notWritten(reference) });
  // Un script gardé par l’agent ne tourne qu’accepté ; la vérification (`check`) le lance avant.
  if (declared.kept === "toValidate" && caller !== "vérification")
    throw new AlfredError({ message: text.toValidate(reference) });
  // Un script (bash, PowerShell, Python) est lancé par Alfred lui-même, qui le note au journal.
  if (declared.runtime && declared.runtime !== "ts")
    return pagesCore.functionsCall({
      function: reference,
      input,
      caller,
      ...(sample ? { examples: true } : {}),
    });
  if (active >= MAX_ACTIVE_CALLS) throw new AlfredError({ message: text.tooManyCalls });
  const host = hostFor(module, sample, accounts, passage);
  const callId = `c${++sequence}`;
  const started = performance.now();
  active += 1;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    await host.ready;
    const output = await new Promise<unknown>((resolve, reject) => {
      host.pending.set(callId, { resolve, reject });
      timer = setTimeout(() => {
        host.pending.delete(callId);
        reject(new AlfredError({ message: text.noAnswer(reference, CALL_TIMEOUT_MS / 1000) }));
      }, CALL_TIMEOUT_MS);
      host.frame.contentWindow?.postMessage(
        {
          alfred: ALFRED_MESSAGE,
          kind: "event",
          name: "call",
          // La révision recharge le code de la fonction dès qu’il a changé.
          payload: { callId, function: name, input, revision: String(useShell.getState().revision) },
        } satisfies FrameMessage,
        "*",
      );
    });
    // Attendue par une écoute : la ligne doit arriver avant la fin de son passage.
    const written = quiet ? undefined : record(reference, caller, started, true, undefined, passage);
    if (passage) await written;
    return output;
  } catch (error) {
    const written = record(reference, caller, started, false, error, passage);
    if (passage) await written;
    throw error;
  } finally {
    clearTimeout(timer);
    active -= 1;
  }
}

// La page revient à l’écran (pages gardées montées) : ses états périmés se relisent, les frais ne bougent pas.
frameServices.revisitStates = (identity) => void stateHub.revisit(identity);

frameServices.watchState = (identity, request, listener) => {
  const id = stateHub.watch(identity, request, listener);
  return { unsubscribe: () => stateHub.unwatch(id), refresh: () => stateHub.refresh(id) };
};

frameServices.callFunction = (identity, reference, input) =>
  callFunction(
    reference,
    input,
    identity.reference,
    identity.examples === true,
    accountsFor(reference.split("/")[0] ?? "", identity.module, identity.accounts),
    identity.passage ? { passage: identity.passage } : {},
  );

function record(reference: string, caller: string, started: number, ok: boolean, error?: unknown, passage?: string) {
  const message = error instanceof Error ? error.message : error ? String(error) : undefined;
  return pagesCore
    .journalRecord({
      kind: "function",
      ...(passage ? { passage } : {}),
      subject: reference,
      ok,
      durationMs: Math.round(performance.now() - started),
      summary: ok
        ? messages().shell.functions.calledBy(caller)
        : messages().shell.functions.failedCalledBy(caller, String(message)),
      detail: { caller, ...(message ? { error: message, diagnostics: (error as { detail?: unknown })?.detail } : {}) },
    })
    .catch(() => undefined);
}

/** Résultat d’une exécution de Code Mode, rendu au cœur tel quel. */
export interface AgentCodeResult {
  output?: unknown;
  logs: { level: string; text: string }[];
  error?: { message: string; stack?: unknown };
}

/** Exécutions de Code Mode en cours dans cette coquille : le cœur peut en arrêter une (`agent:codeCancel`). */
const runningCode = new Map<string, (result: AgentCodeResult) => void>();

/** Le cœur arrête une exécution à son échéance : son cadre est retiré. */
export function cancelAgentCode(payload: unknown) {
  const run = (payload as { run?: unknown } | null)?.run;
  if (typeof run === "string") runningCode.get(run)?.({ logs: [], error: { message: "Durée maximale dépassée." } });
}

/** Requêtes que le code d’un agent peut faire : appeler une fonction, lire un état. Le cœur vérifie chacune. */
const AGENT_CODE_METHODS = new Set(["agentCode.started", "agentCode.call", "agentCode.state"]);

/**
 * Code Mode (`alfred run`) : un cadre neuf, isolé comme celui des fonctions, charge le code de l’exécution `run` et
 * le lance. Ses seules requêtes passent au cœur avec l’identifiant de l’exécution ; le cadre est retiré à la fin.
 */
export function runAgentCode(request: { run: string; key: string; input: unknown; timeoutMs: number }) {
  const { info, theme } = useShell.getState();
  if (!info) return Promise.reject(new AlfredError({ message: "Alfred n’a pas fini de démarrer." }));
  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  frame.hidden = true;
  frame.src = `${deskCore.frameBase(info.pageBase)}/host/functions?${new URLSearchParams({ code: request.key, theme })}`;
  const post = (message: FrameMessage) => frame.contentWindow?.postMessage(message, "*");
  return new Promise<AgentCodeResult>((resolve) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = (result: AgentCodeResult) => {
      runningCode.delete(request.run);
      clearTimeout(timer);
      window.removeEventListener("message", listen);
      frame.remove();
      resolve(result);
    };
    const listen = (event: MessageEvent) => {
      if (event.source !== frame.contentWindow || !isFrameMessage(event.data)) return;
      const message = event.data;
      if (message.kind === "event") {
        if (message.name === "ready")
          post({
            alfred: ALFRED_MESSAGE,
            kind: "event",
            name: "run",
            payload: { run: request.run, input: request.input },
          });
        if (message.name === "result") finish(message.payload as AgentCodeResult);
        return;
      }
      if (message.kind !== "request") return;
      const answer = AGENT_CODE_METHODS.has(message.method)
        ? pagesCore.hostCommand(message.method, {
            ...((message.params ?? {}) as Record<string, unknown>),
            run: request.run,
          })
        : Promise.reject(new Error("Code Mode : seulement api.module.fonction(…), api.call(…) et api.states.get(…)."));
      answer.then(
        (result) => post({ alfred: ALFRED_MESSAGE, kind: "response", id: message.id, result }),
        (error: unknown) =>
          post({
            alfred: ALFRED_MESSAGE,
            kind: "response",
            id: message.id,
            error: {
              message: errorMessage(error),
              detail: (error as { detail?: unknown })?.detail,
            },
          }),
      );
    };
    window.addEventListener("message", listen);
    runningCode.set(request.run, finish);
    timer = setTimeout(
      () => finish({ logs: [], error: { message: `Durée maximale dépassée (${request.timeoutMs / 1000} s).` } }),
      request.timeoutMs,
    );
    document.body.append(frame);
  });
}
