/**
 * Sessions d’agent pilotées par Rust (`src-tauri/src/agents/`). L’interface n’a que des commandes fermées — ouvrir,
 * envoyer, orienter, répondre à un accord, interrompre, fermer — et reçoit des événements normalisés : elle ne parle
 * plus aucun protocole, n’écrit jamais sur l’entrée d’un CLI et ne voit ni jeton, ni mot de passe, ni sortie brute.
 */
import { messages } from "../../../i18n";
import { inTauri, invoke, onNativeEvent, toError } from "../../../lib/native";
import { isSecondaryWindow } from "../../../shell/pageWindowMode";
import type {
  Autonomy,
  HarnessEvent,
  HarnessModel,
  HarnessSession,
  InputFile,
  Provider,
  SessionOptions,
  TaskOutput,
} from "./types";

/** Options d’une session ; un appel unique n’a ni outil, ni demande d’accord, ni trace dans l’historique du CLI. */
export interface NativeSessionOptions extends SessionOptions {
  oneShot?: boolean;
  /** Module pour lequel s’ouvre un appel unique : s’il est secret, le cœur exige un modèle secret. */
  module?: string;
  /** Schéma JSON qui contraint la réponse d’un appel unique. */
  outputSchema?: unknown;
  /** Reçoit le résultat structuré d’un appel unique. */
  onStructuredResult?: (value: unknown) => void;
}

type Incoming = (HarnessEvent | { type: "structured"; value: unknown }) & { session: string };

const listeners = new Map<string, (event: Incoming) => void>();
/** Événements arrivés avant que `agents.start` n’ait rendu la poignée de la session. */
const early = new Map<string, Incoming[]>();
let listening = false;

function deliver(event: Incoming) {
  const listener = listeners.get(event.session);
  if (listener) listener(event);
  else early.set(event.session, [...(early.get(event.session) ?? []), event]);
}

function listen() {
  if (listening) return;
  listening = true;
  onNativeEvent("agent:event", (payload) => deliver(payload as Incoming));
}

/**
 * Sessions ouvertes par cette fenêtre, gardées dans `sessionStorage`, qui survit au rechargement de la même fenêtre
 * sans être partagé avec une autre. Un rechargement perd les objets qui pilotaient ces sessions, pas les CLI :
 * reprendre ensuite la même conversation échouait (« thread … already has an active writer » chez Codex). Elles
 * sont donc fermées au démarrage, avant toute nouvelle session.
 */
const OWNED_KEY = "alfred.agentSessions";

function readOwned(): string[] {
  try {
    const value: unknown = JSON.parse(sessionStorage.getItem(OWNED_KEY) ?? "[]");
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];
  } catch {
    return [];
  }
}

function writeOwned(handles: string[]) {
  try {
    if (handles.length) sessionStorage.setItem(OWNED_KEY, JSON.stringify(handles));
    else sessionStorage.removeItem(OWNED_KEY);
  } catch {
    // Sans stockage, un rechargement peut laisser une session ouverte ; Alfred l’arrête à sa fermeture.
  }
}

const own = (handle: string) => writeOwned([...readOwned().filter((item) => item !== handle), handle]);
const disown = (handle: string) => writeOwned(readOwned().filter((item) => item !== handle));

/**
 * Interface de ce chargement de la page, donnée à chaque session qu’elle ouvre. Les tâches déléguées d’une
 * coordinatrice partent dans l’interface qui tient sa session (`delegation.rs`) : une autre interface ouverte sur le
 * même Alfred (fenêtre cachée, navigateur par le pont de développement) les laisse. Une fenêtre secondaire ne lance
 * pas de délégués : ses sessions n’en donnent pas.
 */
export const INTERFACE_ID = typeof crypto !== "undefined" && crypto.randomUUID ? crypto.randomUUID() : `i${Date.now()}`;

let orphansReleased: Promise<void> | undefined;

/**
 * Ferme les sessions du chargement précédent. La délégation l’appelle avant de réclamer des tâches : la tâche d’un
 * délégué ainsi coupé passe « interrompue » et repart dans cette interface.
 */
export function releaseOrphans(): Promise<void> {
  orphansReleased ??= (async () => {
    const orphans = readOwned();
    if (!orphans.length) return;
    // La tâche d’un délégué ainsi coupé reprend dans cette interface (`owner`), pas dans une autre ouverte à côté.
    await Promise.all(
      orphans.map((handle) => invoke("agents.close", { handle, owner: INTERFACE_ID }).catch(() => undefined)),
    );
    writeOwned(readOwned().filter((handle) => !orphans.includes(handle)));
  })();
  return orphansReleased;
}

/**
 * Ouvre la session. Dans la fenêtre, ses événements arrivent par un `Channel` Tauri qui lui est propre : le bus
 * commun perd des messages quand la fenêtre prend du retard. Le navigateur de test passe par ce bus, à travers le
 * pont de développement.
 */
async function startSession(args: Record<string, unknown>): Promise<{ handle: string; sessionId?: string | null }> {
  if (!inTauri) return invoke("agents.start", args);
  const { Channel, invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  const channel = new Channel<Incoming>();
  channel.onmessage = deliver;
  try {
    return await tauriInvoke("alfred_agent_spawn", { args, onEvent: channel });
  } catch (error) {
    throw toError(error);
  }
}

const files = (attachments: readonly InputFile[] = []) =>
  attachments.map(({ path, name, mimeType }) => ({ path, name, ...(mimeType ? { mimeType } : {}) }));

export async function createSession(options: NativeSessionOptions): Promise<HarnessSession> {
  listen();
  await releaseOrphans();
  const autonomy: Autonomy = options.autonomy;
  const opened = await startSession({
    provider: options.provider,
    cwd: options.cwd,
    ...(options.spaceDir ? { spaceDir: options.spaceDir } : {}),
    ...(options.conversation && !options.oneShot ? { conversation: options.conversation } : {}),
    ...(!options.oneShot && !isSecondaryWindow() ? { owner: INTERFACE_ID } : {}),
    ...(options.model ? { model: options.model } : {}),
    ...(options.effort ? { effort: options.effort } : {}),
    ...(options.instructions ? { instructions: options.instructions } : {}),
    ...(options.history ? { history: options.history } : {}),
    ...(options.resumeSessionId ? { resumeSessionId: options.resumeSessionId } : {}),
    ...(options.title ? { title: options.title } : {}),
    autonomy,
    ...(options.oneShot ? { oneShot: true } : {}),
    ...(options.module ? { module: options.module } : {}),
    ...(options.outputSchema ? { outputSchema: options.outputSchema } : {}),
  });
  const handle = opened.handle;
  own(handle);
  let sessionId = opened.sessionId ?? undefined;
  const onEvent = (event: Incoming) => {
    if (event.type === "structured") {
      options.onStructuredResult?.(event.value);
      return;
    }
    const { session: _session, ...rest } = event;
    const harnessEvent = rest as HarnessEvent;
    if (harnessEvent.type === "session") sessionId = harnessEvent.sessionId;
    if (harnessEvent.type === "status" && harnessEvent.status === "closed") {
      listeners.delete(handle);
      disown(handle);
    }
    options.onEvent(harnessEvent);
  };
  listeners.set(handle, onEvent);
  const queued = early.get(handle);
  early.delete(handle);
  for (const event of queued ?? []) onEvent(event);
  const close = async () => {
    await invoke<void>("agents.close", { handle }).catch(() => undefined);
    listeners.delete(handle);
    disown(handle);
  };
  return {
    get sessionId() {
      return sessionId;
    },
    send: (message, attachments, clientId) =>
      invoke<void>("agents.send", {
        handle,
        text: message,
        files: files(attachments),
        ...(clientId ? { clientId } : {}),
      }),
    // Les trois harnais savent orienter une réponse en cours : Codex (`turn/steer`), Claude Code et OpenCode (boîte de
    // réception) prennent le message entre deux étapes et poursuivent leur tâche.
    ...(options.provider === "codex" || options.provider === "claude" || options.provider === "opencode"
      ? {
          steer: (message: string, attachments?: readonly InputFile[], clientId?: string) =>
            invoke<void>("agents.steer", {
              handle,
              text: message,
              files: files(attachments),
              ...(clientId ? { clientId } : {}),
            }),
        }
      : {}),
    answer: (approvalId, optionId) => invoke<void>("agents.answer", { handle, approvalId, optionId }),
    stopTask: (taskId) => invoke<void>("agents.stopTask", { handle, taskId }),
    taskOutput: (taskId, known) =>
      invoke<TaskOutput>("agents.taskOutput", { handle, taskId, ...(known === undefined ? {} : { known }) }),
    cancel: async () =>
      (await invoke<{ interrupted: boolean } | null>("agents.cancel", { handle }))?.interrupted ?? false,
    close,
  };
}

/** Alias de Claude Code, sans version : proposés tant que le CLI n’a pas donné sa liste. */
const CLAUDE_EFFORTS = ["low", "medium", "high", "xhigh", "max"];
const CLAUDE_ALIASES: Record<string, string> = { fable: "Fable", opus: "Opus", sonnet: "Sonnet", haiku: "Haiku" };

/** Modèles connus d’un harnais avant toute lecture : les alias de Claude Code, rien pour les autres. */
export const unreadModels = (provider: Provider): HarnessModel[] =>
  provider === "claude"
    ? [
        { id: "default", name: messages().agent.accountDefaultModel, efforts: CLAUDE_EFFORTS },
        ...Object.entries(CLAUDE_ALIASES).map(([id, name]) => ({ id, name, efforts: CLAUDE_EFFORTS })),
      ]
    : [];

/** Nom d’un alias sans sa version, pour une réponse dont la version lancée n’est pas connue. */
export const aliasName = (model: HarnessModel): string =>
  model.alias && model.id !== "default" ? (CLAUDE_ALIASES[model.id] ?? model.id) : model.name;

/** Catalogue des modèles du CLI installé, lu par Rust. */
export async function listNativeModels(provider: Provider, cwd: string): Promise<HarnessModel[]> {
  const models = await invoke<HarnessModel[] | null>("agents.models", { provider, cwd });
  if (!Array.isArray(models) || !models.length) return unreadModels(provider);
  if (provider !== "claude") return models;
  const account = messages().agent.accountDefaultModel;
  return models.map((model) =>
    model.id === "default" ? { ...model, name: model.resolved ? `${account} (${model.name})` : account } : model,
  );
}

export interface ProbeResult {
  installed: boolean;
  version?: string | null;
  loggedIn?: boolean | null;
}

export function probe(provider: Provider): Promise<ProbeResult> {
  return invoke<ProbeResult>("agents.probe", { provider });
}
