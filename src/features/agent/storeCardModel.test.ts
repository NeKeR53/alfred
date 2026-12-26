/** Harnais et modèle changés sur la fiche : le fil les prend à la demande suivante (AP-135). */
import { beforeEach, expect, it, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { createSession, type HarnessSession, type SessionOptions } from "./harness";
import type { UserMessage } from "./model";
import { chooseHarness } from "./panel/agentCard";
import { useAgents } from "./store";
import { ensureThread } from "./threadActions";

const native = vi.hoisted(() => {
  // jsdom n’a pas `matchMedia`, que le magasin de la coque lit à sa création.
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  return {
    listeners: new Map<string, Array<(payload: unknown) => void>>(),
    cards: [] as Record<string, unknown>[],
    /** Retient la prochaine lecture de la liste des agents. */
    hold: undefined as Promise<void> | undefined,
  };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: async (command: string) => {
    if (command === "conversations.list") return [];
    if (command === "roster.list") {
      const agents = structuredClone(native.cards);
      await native.hold;
      return { agents, creator: false };
    }
    return command === "roster.bind" ? { instructions: "Achète.", autonomy: null } : null;
  },
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    native.listeners.set(name, [...(native.listeners.get(name) ?? []), handler]);
    return () => undefined;
  },
}));
vi.mock("./harness", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./harness")>()),
  createSession: vi.fn(),
}));

const opened: SessionOptions[] = [];
const closed: number[] = [];
/** La session en cours ne finit son tour que sur demande. */
let held = false;
let finish: () => void = () => undefined;

beforeEach(() => {
  opened.length = 0;
  closed.length = 0;
  held = false;
  vi.mocked(createSession).mockImplementation(async (options) => {
    const index = opened.push(options) - 1;
    const session = `${options.provider}_${index}`;
    options.onEvent({ type: "session", sessionId: session });
    const send = async () => {
      options.onEvent({ type: "status", status: "responding" });
      const end = () => {
        options.onEvent({ type: "session", sessionId: session });
        options.onEvent({ type: "message", itemId: `m-${session}-${Math.random()}`, content: "Fait.", replace: true });
        options.onEvent({ type: "status", status: "idle" });
      };
      if (held) finish = end;
      else end();
    };
    return { send, close: async () => void closed.push(index) } as unknown as HarnessSession;
  });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    info: { serverPort: 4100 } as AppInfo,
  });
});

const card = (id: string, settings: Record<string, unknown> = {}) => ({
  id,
  name: id,
  mission: "Achète.",
  instructions: "",
  skills: [],
  triggers: [],
  builtIn: false,
  createdBy: "agent",
  available: true,
  memorySource: `agent:${id}`,
  ...settings,
});
/** `propose_agent` ou le formulaire : la fiche change, le cœur l’annonce. */
function propose(id: string, settings: Record<string, unknown> = {}) {
  native.cards = [...native.cards.filter((known) => known.id !== id), card(id, settings)];
  for (const listener of native.listeners.get("roster:changed") ?? []) listener({ agent: id, harness: false });
}

const message = (text: string): UserMessage => ({ text, attachments: [], contexts: [] });
const thread = (id: string) => useAgents.getState().loaded[id]!;
async function ask(id: string, text = "Encore") {
  await useAgents.getState().send(id, message(text));
  await vi.waitFor(() => expect(thread(id).turns.at(-1)?.status).toBe("done"));
}
const last = () => opened.at(-1)!;

it("le fil existant prend le modèle de la fiche à la demande suivante, même après fresh_start", async () => {
  await useAgents.getState().load();
  propose("shopping");
  const id = await ensureThread("shopping");
  await ask(id);
  expect(last()).toMatchObject({ provider: "claude", model: undefined });

  // La demande part avant la relecture de la liste, qui attend encore son délai de regroupement.
  propose("shopping", { provider: "claude", model: "haiku" });
  await ask(id);
  expect(last()).toMatchObject({ provider: "claude", model: "haiku", resumeSessionId: "claude_0" });
  expect(thread(id)).toMatchObject({ provider: "claude", model: "haiku" });

  propose("shopping", { provider: "claude", model: "sonnet" });
  useAgents.setState((state) => ({
    loaded: { ...state.loaded, [id]: { ...state.loaded[id]!, freshStart: { reason: "sujet", at: Date.now() } } },
  }));
  await ask(id);
  expect(last()).toMatchObject({ model: "sonnet", resumeSessionId: undefined });
});

it("le dernier choix explicite gagne : la saisie, puis la fiche", async () => {
  await useAgents.getState().load();
  propose("veille", { provider: "claude", model: "haiku" });
  const id = await ensureThread("veille");
  await ask(id);
  expect(last().model).toBe("haiku");
  useAgents.getState().update(id, { model: "opus" });
  propose("veille", { provider: "claude", model: "haiku", mission: "Veille." });
  propose("autre", { provider: "codex", model: "gpt-6" });
  await ask(id);
  expect(last().model).toBe("opus");
  propose("veille", { provider: "claude", model: "sonnet" });
  await ask(id);
  expect(last().model).toBe("sonnet");
});

it("un tour en cours finit sur l’ancien, sans écrire sa session sur le nouveau harnais", async () => {
  await useAgents.getState().load();
  propose("mails", { provider: "claude", model: "haiku" });
  const id = await ensureThread("mails");
  held = true;
  await useAgents.getState().send(id, message("Un"));
  await vi.waitFor(() => expect(thread(id).turns.at(-1)?.status).toBe("running"));
  await vi.waitFor(() => expect(opened).toHaveLength(1));
  propose("mails", { provider: "codex", model: "gpt-6" });
  // L’écran suit dès le changement.
  await vi.waitFor(() => expect(thread(id)).toMatchObject({ provider: "codex", model: "gpt-6" }));
  await useAgents.getState().send(id, message("Deux"));
  expect(closed).toEqual([]);
  held = false;
  finish();
  await vi.waitFor(() => expect(opened).toHaveLength(2));
  await vi.waitFor(() => expect(thread(id).turns.at(-1)?.status).toBe("done"));
  expect(last()).toMatchObject({ provider: "codex", model: "gpt-6", resumeSessionId: undefined });
  expect(closed).toEqual([0]);
  expect(thread(id).sessionId).toBe("codex_1");

  // La fiche perd son harnais : retour au réglage par défaut.
  propose("mails");
  await ask(id);
  expect(last()).toMatchObject({ provider: "claude", model: undefined, resumeSessionId: undefined });
});

it("un fil d’avant, sans réglages notés, prend la fiche une fois ; sans harnais sur la fiche, il garde le sien", async () => {
  await useAgents.getState().load();
  const old = useAgents.getState().create({ agent: "shop", thread: true, provider: "claude", model: "opus" }).id;
  const kept = useAgents.getState().create({ agent: "libre", thread: true, provider: "codex", model: "gpt-6" }).id;
  propose("shop", { provider: "claude", model: "haiku" });
  propose("libre");
  await ask(old);
  expect(last()).toMatchObject({ provider: "claude", model: "haiku" });
  await ask(kept);
  expect(last()).toMatchObject({ provider: "codex", model: "gpt-6" });
});

it("le choix sur la fiche change le fil ; une mission le trouve avec le nouveau modèle", async () => {
  await useAgents.getState().load();
  propose("devis", { provider: "claude", model: "haiku" });
  const id = await ensureThread("devis");
  await ask(id);
  await chooseHarness("devis", "claude", "opus");
  expect(thread(id)).toMatchObject({ provider: "claude", model: "opus", sessionId: "claude_0" });
  // Une mission déclare le modèle du fil avant son tour : juste après `propose_agent`, il est déjà le bon.
  propose("devis", { provider: "codex", model: "gpt-6" });
  await ensureThread("devis");
  expect(thread(id)).toMatchObject({ provider: "codex", model: "gpt-6", sessionId: undefined });
});

it("une liste qui ne répond pas ne retient pas le message plus de deux secondes", async () => {
  await useAgents.getState().load();
  propose("lent", { provider: "claude", model: "haiku" });
  const id = await ensureThread("lent");
  await ask(id);
  native.hold = new Promise(() => undefined);
  propose("lent", { provider: "claude", model: "sonnet" });
  const started = Date.now();
  await useAgents.getState().send(id, message("Encore"));
  await vi.waitFor(() => expect(thread(id).turns.at(-1)?.status).toBe("done"), { timeout: 4_000 });
  expect(Date.now() - started).toBeLessThan(3_000);
  expect(last().model).toBe("haiku");
  native.hold = undefined;
});
