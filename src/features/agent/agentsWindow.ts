/**
 * Fenêtres secondaires (fenêtre Agent détachée, fenêtres de page) : elles affichent et pilotent les conversations sans
 * les reprendre à la fenêtre principale, qui reste leur propriétaire : c’est elle qui garde les sessions (pilotées par
 * Rust), enregistre les conversations et leurs brouillons, et fait tourner les suivis et la délégation.
 *
 * - La fenêtre principale publie l’état des conversations (en-têtes, état d’exécution, conversations chargées, celles
 *   qui ont changé seulement) aux fenêtres qui l’ont demandé, et exécute les actions qu’elles lui envoient.
 * - Dans une fenêtre secondaire, le magasin `useAgents` devient un miroir : son état vient de la principale, ses
 *   actions y sont transmises. Seule la conversation ouverte lui est propre : ouvrir une conversation ici ne change pas
 *   celle de la fenêtre principale. Une fenêtre de page ordinaire ne demande rien : sans conversation, pas d’échange.
 *
 * Le transport passe par les événements Tauri d’une fenêtre à l’autre ; hors de Tauri (navigateur de test, pont de
 * développement), par un `BroadcastChannel`.
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { inTauri, toError } from "../../lib/native";
import { isSecondaryWindow, pageWindowReference } from "../../shell/pageWindowMode";
import { useShell } from "../../shell/store";
import { type ComposerDraft, forwardComposerDrafts, useComposerDrafts } from "./drafts";
import type { Conversation, Turn } from "./model";
import { bindAgentQuestions, forwardTurnWaits, noteMirrors, useAgents, waitForTurn } from "./store";

const STATE_EVENT = "agents-window:state";
const ACTION_EVENT = "agents-window:action";
const REPLY_EVENT = "agents-window:reply";
const HELLO_EVENT = "agents-window:hello";
const BYE_EVENT = "agents-window:bye";
/** La principale vient de (re)démarrer : les fenêtres secondaires se présentent de nouveau. */
const READY_EVENT = "agents-window:ready";
const EVENTS = [STATE_EVENT, ACTION_EVENT, REPLY_EVENT, HELLO_EVENT, BYE_EVENT, READY_EVENT];
/** La fenêtre principale ne répond pas : message montré, et reconnu comme tel dans `loadError`. */
const noMain = () => messages().agent.window.noMain;
/** Rythme maximal des publications : une réponse diffusée ne doit pas inonder la deuxième fenêtre. */
const PUBLISH_MS = 60;

/** Cette fenêtre est-elle la fenêtre Agent détachée (posée par Rust avant le chargement) ? */
export function isAgentsWindow(): boolean {
  return (window as { __ALFRED_AGENTS_WINDOW__?: unknown }).__ALFRED_AGENTS_WINDOW__ === true;
}

type State = ReturnType<typeof useAgents.getState>;
type Message = { name: string; payload: unknown };

/** Clés d’état recopiées dans le miroir ; `activeId` reste propre à chaque fenêtre. */
const SHARED_KEYS = ["headers", "runtime", "defaults", "titling", "ready", "loadError", "saveError", "follow"] as const;

export interface StatePatch {
  shared: Partial<Pick<State, (typeof SHARED_KEYS)[number]>>;
  /** Conversations chargées qui ont changé depuis la dernière publication. */
  loaded: Record<string, Conversation>;
  /** Conversations qui ne sont plus chargées. */
  removed: string[];
  /** Clés partagées devenues vides : JSON ne transporte pas `undefined`. */
  cleared?: (typeof SHARED_KEYS)[number][];
  /** Publication complète : le miroir remplace tout. */
  full?: boolean;
}

export interface Transport {
  /** Sans `target`, vers toutes les autres fenêtres. Rend (ou promet) `false` si l’envoi a échoué. */
  send(name: string, payload: unknown, target?: string): unknown;
  listen(handler: (message: Message) => void): () => void;
}

/** Transport entre les fenêtres ; `label` est celui de la fenêtre courante. Les envois arrivent dans l’ordre. */
async function windowTransport(label: string): Promise<Transport> {
  if (inTauri) {
    const { emit, emitTo } = await import("@tauri-apps/api/event");
    const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
    // Seuls les événements adressés à cette fenêtre, ou à toutes.
    const current = getCurrentWebviewWindow();
    const listen = current.listen.bind(current);
    const stops: Array<() => void> = [];
    // Chaque envoi est un appel au cœur : sans cette file, deux envois rapprochés peuvent se croiser.
    let queue: Promise<unknown> = Promise.resolve();
    const refused = (error: unknown) => {
      console.warn("Échange entre fenêtres :", error);
      return false;
    };
    return {
      send: (name, payload, target) => {
        const sent = queue
          .then(() => (target ? emitTo(target, name, payload) : emit(name, payload)))
          .then(() => true, refused);
        queue = sent;
        return sent;
      },
      listen: (handler) => {
        let stopped = false;
        // Les envois attendent que l’écoute soit posée : la réponse ne peut pas arriver avant.
        queue = Promise.all(
          EVENTS.map((name) =>
            listen(name, (event) => handler({ name, payload: event.payload })).then((stop) =>
              stopped ? stop() : stops.push(stop),
            ),
          ),
        ).catch(refused);
        return () => {
          stopped = true;
          for (const stop of stops.splice(0)) stop();
        };
      },
    };
  }
  const channel = new BroadcastChannel("alfred-agents-window");
  return {
    send: (name, payload, target) => channel.postMessage({ name, payload, target }),
    listen: (handler) => {
      const listener = (event: MessageEvent<Message & { target?: string }>) => {
        if (!event.data.target || event.data.target === label) handler(event.data);
      };
      channel.addEventListener("message", listener);
      return () => channel.removeEventListener("message", listener);
    },
  };
}

/** Ce qui a changé dans l’état depuis `previous` (comparaison par référence, comme zustand). */
export function diffState(state: State, previous: State | undefined): StatePatch {
  const shared: StatePatch["shared"] = {};
  for (const key of SHARED_KEYS)
    if (!previous || state[key] !== previous[key]) Object.assign(shared, { [key]: state[key] });
  const loaded: Record<string, Conversation> = {};
  for (const [id, conversation] of Object.entries(state.loaded))
    if (!previous || previous.loaded[id] !== conversation) loaded[id] = conversation;
  const removed = previous ? Object.keys(previous.loaded).filter((id) => !(id in state.loaded)) : [];
  const cleared = SHARED_KEYS.filter((key) => key in shared && shared[key] === undefined);
  return { shared, loaded, removed, ...(cleared.length ? { cleared } : {}), ...(previous ? {} : { full: true }) };
}

/** Applique une publication de la fenêtre principale à l’état du miroir. */
export function applyPatch(state: State, patch: StatePatch): Partial<State> {
  const loaded = patch.full ? { ...patch.loaded } : { ...state.loaded, ...patch.loaded };
  for (const id of patch.removed) delete loaded[id];
  const cleared = Object.fromEntries((patch.cleared ?? []).map((key) => [key, undefined]));
  return { ...patch.shared, ...cleared, loaded };
}

const isEmpty = (patch: StatePatch) =>
  !Object.keys(patch.shared).length && !Object.keys(patch.loaded).length && !patch.removed.length && !patch.full;

/** Demandes d’une fenêtre secondaire qui ne sont pas des actions du magasin. */
const SERVED: Record<string, (...args: never[]) => unknown> = {
  waitForTurn: (id: string) => waitForTurn(id),
  saveDrafts: async (changed: Record<string, ComposerDraft>) => {
    const drafts = useComposerDrafts.getState();
    await drafts.load();
    for (const [id, draft] of Object.entries(changed)) drafts.update(id, () => draft);
  },
  discardDraft: async (id: string) => {
    await useComposerDrafts.getState().load();
    await useComposerDrafts.getState().discardUnreadable(id);
  },
};

let serving: Promise<() => void> | undefined;

/**
 * Fenêtre principale : publie l’état des conversations vers les fenêtres secondaires et exécute leurs actions. Le
 * transport est injectable pour les tests.
 */
export function serveAgentsWindow(transport?: Transport): Promise<() => void> {
  if (transport) return serve(transport);
  serving ??= windowTransport("main").then(serve);
  return serving;
}

async function serve(channel: Transport): Promise<() => void> {
  /** Fenêtres qui affichent les conversations, avec le dernier état envoyé à chacune. */
  const clients = new Map<string, State | undefined>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const publish = () => {
    timer = undefined;
    const state = useAgents.getState();
    for (const [client, sent] of clients) {
      const patch = diffState(state, sent);
      clients.set(client, state);
      if (!isEmpty(patch)) channel.send(STATE_EVENT, patch, client);
    }
  };
  const schedule = () => {
    if (clients.size) timer ??= setTimeout(publish, PUBLISH_MS);
  };
  const stopStore = useAgents.subscribe(schedule);
  const stopChannel = channel.listen(({ name, payload }) => {
    const { from } = (payload ?? {}) as { from?: string };
    if (!from) return;
    if (name === BYE_EVENT) {
      clients.delete(from);
      noteMirrors(clients.size);
    }
    if (name === HELLO_EVENT) {
      // Une fenêtre (r)ouverte : tout l’état, puis les changements. La principale n’a peut-être encore rien chargé.
      bindAgentQuestions();
      if (!useAgents.getState().ready)
        void useAgents
          .getState()
          .load()
          .catch((error) => console.warn("Conversations non chargées :", error));
      clients.set(from, undefined);
      noteMirrors(clients.size);
      clearTimeout(timer);
      publish();
      return;
    }
    if (name !== ACTION_EVENT) return;
    const { id, action, args } = payload as { id: string; action: string; args: unknown[] };
    const run = async () => {
      const store = useAgents.getState() as unknown as Record<string, unknown>;
      const handler = Object.hasOwn(SERVED, action)
        ? SERVED[action]
        : FORWARDED.has(action)
          ? store[action]
          : undefined;
      if (typeof handler !== "function") throw new Error(`Action inconnue de la page Agent : ${action}`);
      return (handler as (...values: unknown[]) => unknown)(...args);
    };
    void run().then(
      (result) => channel.send(REPLY_EVENT, { id, result: result ?? null }, from),
      (error: unknown) => channel.send(REPLY_EVENT, { id, error: errorMessage(error) }, from),
    );
  });
  channel.send(READY_EVENT, null);
  return () => {
    clearTimeout(timer);
    stopStore();
    stopChannel();
    noteMirrors(0);
  };
}

/** Actions qu’une fenêtre secondaire peut demander à la principale. */
const FORWARDED = new Set([
  "retryLoad",
  "retrySave",
  "flush",
  "setDefaults",
  "ensureLoaded",
  "create",
  "update",
  "rename",
  "archive",
  "unarchive",
  "markUnread",
  "send",
  "retry",
  "resend",
  "fork",
  "reorderQueued",
  "moveQueued",
  "sendQueuedNow",
  "unqueue",
  "editQueued",
  "cancel",
  "stop",
  "stopTask",
  "loadTasks",
  "taskOutput",
  "show",
  "answerApproval",
  "answerQuestion",
  "remove",
  "undoTurn",
  "undoTurns",
]);

let mirrored = false;

/** Fenêtre secondaire : affiche une conversation dans la page Agent de la principale, ramenée devant. */
let showInMain: ((id: string) => Promise<void>) | undefined;

/**
 * Affiche une conversation sur la page Agent de la fenêtre principale, la seule qui montre les vues des modules ;
 * depuis la fenêtre principale, sans effet si elle y est déjà.
 */
export async function showOnAgentPage(id: string): Promise<void> {
  if (showInMain) return showInMain(id);
  const agents = useAgents.getState();
  if (useShell.getState().view.kind !== "agent" || agents.activeId !== id) await agents.show(id);
}

/** Ramène la fenêtre principale au premier plan. */
async function focusMain() {
  if (!inTauri) return;
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  await tauriInvoke("alfred_show_main_window").catch((error) => console.warn("Fenêtre principale :", error));
}

async function currentLabel(): Promise<string> {
  if (!inTauri) return `page-${crypto.randomUUID()}`;
  return (await import("@tauri-apps/api/webviewWindow")).getCurrentWebviewWindow().label;
}

/**
 * Fenêtre secondaire : le magasin devient le miroir de celui de la fenêtre principale. À appeler avant le premier
 * rendu : les actions sont remplacées tout de suite, le transport s’ouvre ensuite.
 */
export function mirrorAgents(transport?: Transport, page = pageWindowReference() !== null): () => void {
  if (mirrored) return () => undefined;
  mirrored = true;
  const ready = currentLabel().then(async (label) => ({ label, channel: transport ?? (await windowTransport(label)) }));
  const send = (name: string, payload: object) =>
    ready.then(({ channel, label }) => channel.send(name, { ...payload, from: label }, "main"));
  const original = useAgents.getState();
  const waiting = new Map<string, { resolve: (value: unknown) => void; reject: (error: Error) => void }>();
  /** Créées ici, pas encore publiées par la principale : une publication partie avant ne les efface pas. */
  const created = new Map<string, Conversation>();
  const call = (action: string, args: unknown[]) =>
    new Promise<unknown>((resolve, reject) => {
      const id = crypto.randomUUID();
      waiting.set(id, { resolve, reject });
      void send(ACTION_EVENT, { id, action, args }).then((sent) => {
        // Pas partie : l’appelant l’apprend, et l’action n’est jamais faite ici à la place de la principale.
        if (sent === false && waiting.delete(id)) reject(new Error(noMain()));
      });
    });
  const forwarders: Record<string, unknown> = {};
  for (const action of FORWARDED) forwarders[action] = (...args: unknown[]) => call(action, args);

  /** Vrai dès que cette fenêtre a demandé l’état : elle le redemande si la principale redémarre. */
  let asked = false;
  let answered: Promise<void> | undefined;
  let settle: (() => void) | undefined;
  const hello = () => {
    asked = true;
    answered ??= new Promise<void>((resolve) => {
      settle = resolve;
      void send(HELLO_EVENT, {}).then((sent) => {
        if (sent !== false) return;
        useAgents.setState({ loadError: noMain() });
        resolve();
      });
    });
    return answered;
  };
  const receive = (patch: StatePatch) => {
    for (const header of patch.shared.headers ?? []) created.delete(header.id);
    useAgents.setState((state) => {
      const next = applyPatch(state, patch);
      if (!created.size) return next;
      const own = [...created.values()].map(({ turns: _turns, ...header }) => header);
      return {
        ...next,
        loaded: { ...Object.fromEntries(created), ...next.loaded },
        ...(next.headers ? { headers: [...own, ...next.headers] } : {}),
      };
    });
    // Prête ou en échec : la principale a répondu. Encore en chargement, sa suite arrive.
    const { ready: loaded, loadError } = useAgents.getState();
    if (loaded || (loadError && loadError !== noMain())) settle?.();
  };
  const reload = () => {
    settle?.();
    answered = undefined;
    return hello();
  };

  showInMain = async (id) => {
    await call("show", [id]);
    await focusMain();
  };
  forwardTurnWaits((id) => call("waitForTurn", [id]) as Promise<Turn>);
  forwardComposerDrafts({
    save: async (changed) => void (await call("saveDrafts", [changed])),
    discard: async (id) => void (await call("discardDraft", [id])),
  });
  useAgents.setState({
    ...forwarders,
    // Les conversations viennent de la fenêtre principale : charger, c’est lui demander l’état complet.
    load: hello,
    retryLoad: async () => {
      // Elle a répondu par un échec de lecture : c’est elle qui relit.
      if (useAgents.getState().loadError !== noMain())
        void call("retryLoad", []).catch((error) => console.warn("Conversations non chargées :", error));
      await reload();
    },
    // La conversation ouverte reste propre à cette fenêtre ; elle se charge et se lit dans la principale.
    open: async (id: string | null) => {
      useAgents.setState({ activeId: id });
      if (!id) return;
      await call("ensureLoaded", [id]);
      if (useAgents.getState().loaded[id]?.unread) await call("update", [id, { unread: false }]);
    },
    // Une fenêtre de page n’a pas de page Agent : la conversation s’y ouvre dans la principale, ramenée devant.
    show: async (id: string) => {
      if (!page) return useAgents.getState().open(id);
      await showInMain?.(id);
    },
    // Créée ici aussitôt (la page l’affiche sans attendre), et sous le même identifiant dans la principale.
    create: (options = {}) => {
      const conversation = original.create({ ...options, id: options.id ?? crypto.randomUUID() });
      created.set(conversation.id, conversation);
      const { provider, model, effort, cwd, autonomy, title } = conversation;
      call("create", [{ ...options, provider, model, effort, cwd, autonomy, title, id: conversation.id }]).catch(() =>
        created.delete(conversation.id),
      );
      return conversation;
    },
    remove: async (id: string) => {
      created.delete(id);
      await call("remove", [id]);
    },
    // Depuis une page agent, la reprise s’affiche dans la page de cette fenêtre aussi.
    fork: async (...args: Parameters<State["fork"]>) => {
      const result = (await call("fork", args)) as Awaited<ReturnType<State["fork"]>>;
      const origin = useAgents.getState().loaded[args[0]]?.origin;
      if (origin?.agent) useShell.getState().showPageConversation(origin.reference, result.id, args[0]);
      return result;
    },
    editQueued: (id: string, queuedId: string, text: string) => {
      if (!text.trim()) throw new Error(messages().agent.store.typeMessage);
      void call("editQueued", [id, queuedId, text]);
    },
    // La file se lit ici ; le message est retiré dans la principale.
    unqueue: (id: string, queuedId: string) => {
      const item = useAgents.getState().runtime[id]?.queued.find((queued) => queued.id === queuedId);
      void call("unqueue", [id, queuedId]);
      return item?.message;
    },
  } as Partial<State>);
  let stop: () => void = () => undefined;
  void ready.then(({ channel }) => {
    stop = channel.listen(({ name, payload }) => {
      if (name === STATE_EVENT) receive(payload as StatePatch);
      if (name === READY_EVENT) {
        // La principale a redémarré : elle ne répondra plus aux demandes d’avant.
        for (const pending of waiting.values()) pending.reject(new Error(noMain()));
        waiting.clear();
        if (asked) void reload();
      }
      if (name === REPLY_EVENT) {
        const { id, result, error } = payload as { id: string; result?: unknown; error?: string };
        const pending = waiting.get(id);
        waiting.delete(id);
        if (error !== undefined) pending?.reject(new Error(error));
        else pending?.resolve(result);
      }
    });
    // La fenêtre Agent montre toujours les conversations ; une fenêtre de page, seulement si elle en affiche.
    if (!page) void hello();
  });
  const bye = () => void send(BYE_EVENT, {});
  window.addEventListener("pagehide", bye);
  return () => {
    window.removeEventListener("pagehide", bye);
    settle?.();
    stop();
  };
}

/** Ouvre (ou ramène) la fenêtre Agent détachée. */
export async function openAgentsWindow(): Promise<void> {
  if (!inTauri) throw new Error(messages().agent.window.desktopOnly);
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  try {
    await tauriInvoke("alfred_open_agents_window");
  } catch (error) {
    throw toError(error);
  }
}

// Une fenêtre secondaire devient miroir dès le chargement du module, avant le premier rendu.
if (typeof window !== "undefined" && isSecondaryWindow()) mirrorAgents();
