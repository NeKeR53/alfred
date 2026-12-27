/**
 * Pont de la pastille (`pill:agent`) : le message va dans le fil d’Alfred (AP-15), quel que soit l’identifiant envoyé ;
 * une réponse à une question ne va que dans la conversation qui l’a posée.
 */
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: vi.fn(),
  onNativeEvent: vi.fn(),
}));

const store = vi.hoisted(() => ({
  created: [] as Array<Record<string, unknown>>,
  sent: [] as Array<{ id: string; text: string; contexts: Array<{ id: string; title: string; text: string }> }>,
  loaded: {} as Record<
    string,
    { id: string; archived: boolean; turns?: Array<{ id?: string; status: string; text?: string; subject?: string }> }
  >,
  headers: [] as Array<{ id: string }>,
  loadError: undefined as string | undefined,
  finish: undefined as ((turn: unknown) => void) | undefined,
  messageId: undefined as string | undefined,
  /** Un message glissé dans la réponse clôt le tour de la pastille : la réponse finit dans un autre tour. */
  steered: false,
  /** Messages en attente dans la file, et ceux que la pastille en fait partir. */
  queued: [] as Array<{ id: string }>,
  relaunched: [] as string[],
  threads: [] as string[],
  recorded: [] as string[][],
  stopped: [] as string[],
  cancelled: [] as string[],
  thread: "fil-alfred",
  /** Le tour ne finit pas : la fenêtre se recharge avant. */
  silent: false,
}));

// Le fil d’Alfred : trouvé, adopté ou créé par `ensureThread` (testé avec la section Agents du menu).
vi.mock("../agent/threadActions", () => ({
  ensureThread: async (agent = "alfred") => {
    store.threads.push(agent);
    store.loaded[store.thread] ??= { id: store.thread, archived: false };
    return store.thread;
  },
}));

vi.mock("../agent/store", () => ({
  useAgents: {
    getState: () => ({
      loaded: store.loaded,
      headers: store.headers,
      loadError: store.loadError,
      runtime: { [store.thread]: { queued: store.queued } },
      sendQueuedNow: async (_id: string, queuedId: string) => {
        store.relaunched.push(queuedId);
        store.queued.length = 0;
        queueMicrotask(() => store.finish?.({ id: queuedId, status: "done", text: "C’est fait." }));
      },
      ready: true,
      record: async (...args: string[]) => void store.recorded.push(args),
      stop: async (id: string) => void store.stopped.push(id),
      cancel: async (id: string) => void store.cancelled.push(id),
      ensureLoaded: async () => {
        if (store.loadError) delete store.loaded[store.thread];
      },
      create: (options: Record<string, unknown>) => {
        store.created.push(options);
        const id = (options.id as string | undefined) ?? "pastille-nouvelle";
        store.loaded[id] = { id, archived: false };
        return { id };
      },
      send: async (
        id: string,
        message: { text: string; contexts: Array<{ id: string; title: string; text: string }> },
        options?: { messageId?: string },
      ) => {
        store.sent.push({ id, text: message.text, contexts: message.contexts });
        store.messageId = options?.messageId;
        if (store.silent) return;
        // Le tour se termine une fois le message parti.
        if (store.steered) store.loaded[id].turns = [{ id: options?.messageId, status: "done" }];
        if (store.queued.length > 0) {
          store.queued[0] = { id: options?.messageId ?? "" };
          queueMicrotask(() => store.finish?.({ id: "tour-en-panne", status: "error", text: "" }));
          return;
        }
        const ended = store.steered ? "message-suivant" : options?.messageId;
        queueMicrotask(() => store.finish?.({ id: ended, status: "done", text: "C’est fait." }));
      },
    }),
  },
  waitForTurn: () =>
    new Promise((resolve) => {
      store.finish = resolve;
    }),
}));

vi.mock("../agent/model", async (original) => ({
  ...(await original<typeof import("../agent/model")>()),
  markedText: (turn: { text: string }) => turn.text,
  aboutTurn: (turn: { subject?: string }) => (turn.subject ? { subject: turn.subject } : {}),
}));
const noted = vi.hoisted(() => [] as unknown[][]);
vi.mock("../agent/userWords", () => ({
  noteUserWords: (...args: unknown[]) => noted.push(args),
  sendUserMessage: async (id: string, message: never, messageId?: string) =>
    (await import("../agent/store")).useAgents.getState().send(id, message, { now: true, messageId }),
}));
vi.mock("./work", () => ({ bindWork: () => () => undefined }));

import { invoke } from "../../lib/native";
import { runPillRequest, runPillStop } from "./agentBridge";

beforeEach(() => {
  store.created.length = 0;
  store.sent.length = 0;
  for (const key of Object.keys(store.loaded)) delete store.loaded[key];
  store.finish = undefined;
  store.headers.length = 0;
  store.loadError = undefined;
  store.threads.length = 0;
  store.steered = false;
  store.queued.length = 0;
  store.relaunched.length = 0;
  store.silent = false;
  sessionStorage.clear();
});

const request = { requestId: "r1", text: "Ferme le ticket PROJ-12", contexts: [{ title: "Pastille", text: "Court." }] };

it("envoie le message de la pastille dans le fil d’Alfred et rend la réponse, sans créer de conversation « Pastille »", async () => {
  const answer = await runPillRequest({ ...request, conversation: "pastille-1", pastille: true });
  expect(store.threads).toEqual(["alfred"]);
  expect(store.created).toEqual([]);
  expect(store.sent).toEqual([
    {
      id: "fil-alfred",
      text: "Ferme le ticket PROJ-12",
      contexts: [{ id: expect.any(String), title: "Pastille", text: "Court." }],
    },
  ]);
  expect(store.messageId).toBe("pill-r1");
  // L’identifiant du fil revient au cœur, qui le garde à la place de l’ancienne conversation « Pastille ».
  expect(answer).toEqual({ conversation: "fil-alfred", status: "done", turn: "pill-r1", text: "C’est fait." });
});

it("une action déjà faite laisse sa trace dans le fil de l’agent, sans lui écrire (AP-111)", async () => {
  store.loaded["c-mails"] = { id: "c-mails", archived: false };
  const text = "Accord : « Envoyer » pour Paul.";
  const done = { requestId: "r8", conversation: "c-mails", pastille: false, contexts: [], text, done: "Envoyé à Paul" };
  expect(await runPillRequest(done)).toEqual({ conversation: "c-mails", status: "done", text: "" });
  expect(store.recorded).toEqual([["c-mails", "pill-r8", text, "Envoyé à Paul"]]);
  expect(store.sent).toEqual([]);
});

it("le message resté dans la file après une panne part quand même : la pastille ne réfléchit pas pour rien (AP-64)", async () => {
  store.queued.push({ id: "attente" });
  store.loaded["fil-alfred"] = { id: "fil-alfred", archived: false, turns: [] };
  const answer = await runPillRequest({ ...request, requestId: "r9", conversation: "pastille-1", pastille: true });
  expect(store.relaunched).toEqual(["pill-r9"]);
  expect(answer).toMatchObject({ status: "done", text: "C’est fait." });
});

it("une ancienne conversation « Pastille », même archivée, ne reçoit plus rien : le fil d’Alfred la remplace", async () => {
  store.loaded["pastille-1"] = { id: "pastille-1", archived: true };
  const answer = await runPillRequest({ ...request, requestId: "r2", conversation: "pastille-1", pastille: true });
  expect(store.created).toEqual([]);
  expect(store.sent.map(({ id }) => id)).toEqual(["fil-alfred"]);
  expect(answer.conversation).toBe("fil-alfred");
});

it("une réponse à une question ne part pas ailleurs quand sa conversation a disparu", async () => {
  const answer = await runPillRequest({ ...request, conversation: "c-supprimee", pastille: false });
  expect(answer.status).toBe("gone");
  expect(answer.error).toMatch(/supprimée/);
  expect(store.created).toEqual([]);
  expect(store.sent).toEqual([]);
});

it("la réponse à une question posée pendant une automatisation va dans le fil de son agent (AP-53)", async () => {
  await runPillRequest({ ...request, requestId: "r5", conversation: "agent:mails", pastille: false });
  expect(store.threads).toEqual(["mails"]);
  expect(store.sent).toHaveLength(1);
  expect(store.created).toEqual([]);
});

it("les mots de l’utilisateur comptent pour l’accord d’une maquette, dans la conversation qui les reçoit (AP-57)", async () => {
  await runPillRequest({ ...request, requestId: "r6", conversation: "pastille-1", pastille: true });
  expect(noted).toEqual([]);
  await runPillRequest({ ...request, requestId: "r7", conversation: "pastille-1", pastille: true, said: "Oui, vas-y" });
  expect(noted).toEqual([["fil-alfred", "Oui, vas-y"]]);
});

it("un fil listé mais illisible n’est jamais remplacé par un neuf : la panne revient à la pastille", async () => {
  store.headers.push({ id: "fil-alfred" });
  store.loadError = "Conversation illisible";
  await expect(runPillRequest({ ...request, conversation: "pastille-1", pastille: true })).rejects.toThrow(
    "Conversation illisible",
  );
  expect(store.created).toEqual([]);
  expect(store.sent).toEqual([]);
});

it("un message glissé dans la réponse ne laisse pas la pastille sans réponse (AP-38)", async () => {
  store.steered = true;
  const answer = await runPillRequest({ ...request, requestId: "r9", conversation: "pastille-1", pastille: true });
  expect(answer).toMatchObject({ status: "done", text: "C’est fait." });
});

it("« Arrêter » dans la pastille arrête l’agent et tout ce qu’il a confié, voix comprise (AP-80)", async () => {
  await runPillStop({ requestId: "s1", conversation: "fil-alfred" });
  expect(store.stopped).toEqual(["fil-alfred"]);
  vi.mocked(invoke).mockImplementation(async (command: string) =>
    command === "agents.tasks.stop" ? { running: ["worker"], turns: [], tasks: ["t1"] } : null,
  );
  await runPillStop({ requestId: "s2", coordinator: "fil-alfred" });
  expect(store.cancelled).toEqual(["worker"]);
  expect(invoke).toHaveBeenCalledWith("voice.hush");
  // Un refus du cœur revient à la pastille, qui le dit.
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "agents.tasks.stop") throw new Error("Base indisponible");
    return null;
  });
  await expect(runPillStop({ requestId: "s3", coordinator: "fil-alfred" })).rejects.toThrow("Base indisponible");
});

/** Un cœur qui garde ses demandes : la réservation survit au rechargement de la fenêtre, comme dans `state.rs`. */
function core() {
  const waiting = new Map<string, Record<string, unknown>>();
  const claimed = new Set<string>();
  const resolved: Array<Record<string, unknown>> = [];
  const events = new Map<string, (payload: unknown) => void>();
  const call = async (command: string, args: Record<string, unknown> = {}) => {
    const id = args.requestId as string;
    if (command === "ui.waiting") return args.name === "pill:agent" ? [...waiting.values()] : [];
    if (command === "ui.idle") return true;
    if (command === "ui.claim") {
      if (!waiting.has(id) || claimed.has(id)) return false;
      claimed.add(id);
      return true;
    }
    if (command === "ui.resolve") {
      resolved.push(args);
      waiting.delete(id);
    }
    return null;
  };
  /** Ouvre la coquille, ou la recharge : modules neufs, même `sessionStorage`, même cœur. */
  const open = async () => {
    vi.resetModules();
    events.clear();
    const native = await import("../../lib/native");
    vi.mocked(native.invoke).mockImplementation(call as typeof native.invoke);
    vi.mocked(native.onNativeEvent).mockImplementation((name, listener) => {
      events.set(name, listener as (payload: unknown) => void);
      return () => undefined;
    });
    (await import("./agentBridge")).bindPillAgent();
  };
  const ask = (payload: Record<string, unknown>) => {
    waiting.set(payload.requestId as string, payload);
    events.get("pill:agent")?.(payload);
  };
  return { ask, open, resolved, waiting, claimed };
}

const spoken = { ...request, conversation: "pastille-1", pastille: true };

it("après un rechargement, la pastille sait tout de suite que sa demande est interrompue, et le dit", async () => {
  const heart = core();
  store.silent = true;
  await heart.open();
  heart.ask({ ...spoken, requestId: "coupee" });
  await vi.waitFor(() => expect(store.sent).toHaveLength(1));
  // Le magasin relit le tour coupé comme arrêté.
  store.loaded["fil-alfred"].turns = [{ id: "pill-coupee", status: "cancelled" }];
  await heart.open();
  await vi.waitFor(() => expect(heart.resolved).toHaveLength(1));
  expect(heart.resolved[0]).toMatchObject({
    requestId: "coupee",
    result: { conversation: "fil-alfred", status: "cancelled", error: expect.stringMatching(/interrompue/) },
  });
  // Rien n’est renvoyé à l’agent : son travail a pu commencer.
  expect(store.sent).toHaveLength(1);
  // Dite une fois : le rechargement suivant n’a plus rien à dire.
  await heart.open();
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(heart.resolved).toHaveLength(1);
});

it("après un rechargement, une demande restée dans la file se dit non envoyée, sans partir seule", async () => {
  const heart = core();
  store.silent = true;
  await heart.open();
  heart.ask({ ...spoken, requestId: "en-file" });
  await vi.waitFor(() => expect(store.sent).toHaveLength(1));
  store.loaded["fil-alfred"].turns = [{ id: "tour-coupe", status: "cancelled" }];
  store.queued.push({ id: "pill-en-file" });
  await heart.open();
  await vi.waitFor(() => expect(heart.resolved).toHaveLength(1));
  expect(heart.resolved[0]).toMatchObject({
    requestId: "en-file",
    result: { status: "cancelled", error: expect.stringMatching(/pas partie.*attend dans la conversation/) },
  });
  expect(store.relaunched).toEqual([]);
  expect(store.sent).toHaveLength(1);
});

it("après un rechargement, une réponse déjà finie revient à la pastille au lieu d’une panne", async () => {
  const heart = core();
  store.silent = true;
  await heart.open();
  heart.ask({ ...spoken, requestId: "finie" });
  await vi.waitFor(() => expect(store.sent).toHaveLength(1));
  store.loaded["fil-alfred"].turns = [
    { id: "pill-finie", status: "done", text: "Ticket fermé.", subject: "Ticket des builds" },
  ];
  await heart.open();
  await vi.waitFor(() => expect(heart.resolved).toHaveLength(1));
  expect(heart.resolved[0]).toMatchObject({
    result: { status: "done", text: "Ticket fermé.", subject: "Ticket des builds" },
  });
});

it("une demande prise par une autre fenêtre lui reste : le rechargement de celle-ci n’y touche pas", async () => {
  const heart = core();
  heart.waiting.set("ailleurs", { ...spoken, requestId: "ailleurs" });
  heart.claimed.add("ailleurs");
  await heart.open();
  await heart.open();
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(heart.resolved).toEqual([]);
  expect(store.sent).toEqual([]);
});

it("deux demandes dans la même réponse : la dernière seule la montre et la dit (AP-137)", async () => {
  store.silent = true;
  store.loaded["fil-alfred"] = {
    id: "fil-alfred",
    archived: false,
    turns: [
      { id: "pill-premier", status: "done", user: { text: "a", attachments: [], contexts: [] } },
      { id: "pill-second", status: "running", user: { text: "b", attachments: [], contexts: [] } },
    ],
  } as never;
  const first = runPillRequest({ ...request, requestId: "premier", conversation: "pastille-1", pastille: true });
  await vi.waitFor(() => expect(store.sent).toHaveLength(1));
  store.finish?.({ id: "pill-second", status: "done", text: "Les deux sont faits." });
  expect(await first).toMatchObject({ status: "done", text: "" });
});

it("un message tapé en plein tour porte la réponse : la demande rend ce tour, que le cœur n’annonce qu’une fois (AP-161)", async () => {
  store.silent = true;
  store.loaded["fil-alfred"] = {
    id: "fil-alfred",
    archived: false,
    turns: [
      { id: "pill-question", status: "done", user: { text: "a", attachments: [], contexts: [] } },
      { id: "tape", status: "done", user: { text: "b", attachments: [], contexts: [] } },
    ],
  } as never;
  const answer = runPillRequest({ ...request, requestId: "question", conversation: "pastille-1", pastille: true });
  await vi.waitFor(() => expect(store.sent).toHaveLength(1));
  store.finish?.({ id: "tape", status: "done", text: "Les deux sont faits." });
  expect(await answer).toMatchObject({ status: "done", text: "Les deux sont faits.", turn: "tape" });
});
