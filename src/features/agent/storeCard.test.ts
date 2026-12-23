/** Fiche changée pendant une conversation : le harnais la reçoit au message suivant, sans perdre la conversation. */
import { expect, it, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { createSession, type HarnessSession, type SessionOptions } from "./harness";
import type { UserMessage } from "./model";
import { useAgents } from "./store";

const native = vi.hoisted(() => {
  // jsdom n’a pas `matchMedia`, que le magasin de la coque lit à sa création.
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  return { listeners: new Map<string, (payload: unknown) => void>() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: async (command: string) => {
    if (command === "conversations.list") return [];
    return command === "roster.bind" ? { instructions: "Range.", autonomy: "ask" } : null;
  },
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    // Le magasin des agents écoute aussi la liste des agents : chaque abonné reçoit l’événement.
    const others = native.listeners.get(name);
    native.listeners.set(name, (payload) => {
      others?.(payload);
      handler(payload);
    });
    return () => undefined;
  },
}));
vi.mock("./harness", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./harness")>()),
  createSession: vi.fn(),
}));

const message = (text: string): UserMessage => ({ text, attachments: [], contexts: [] });

it("un dossier ajouté à la fiche reprend la même session au message suivant ; un autre changement la garde", async () => {
  const opened: SessionOptions[] = [];
  const close = vi.fn(async () => undefined);
  vi.mocked(createSession).mockImplementation(async (options) => {
    opened.push(options);
    options.onEvent({ type: "session", sessionId: "ses_1" });
    const send = async () => {
      options.onEvent({ type: "status", status: "responding" });
      options.onEvent({ type: "message", itemId: `m-${opened.length}`, content: "Fait.", replace: true });
      options.onEvent({ type: "status", status: "idle" });
    };
    return { send, close } as unknown as HarnessSession;
  });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    info: { serverPort: 4100 } as AppInfo,
  });
  await useAgents.getState().load();
  const { id } = useAgents.getState().create({ provider: "opencode", agent: "range", cwd: "/projet" });
  const say = async (text: string) => {
    await useAgents.getState().send(id, message(text));
    await vi.waitFor(() => expect(useAgents.getState().loaded[id]!.turns.at(-1)?.status).toBe("done"));
  };
  const changed = (payload: unknown) => native.listeners.get("roster:changed")!(payload);
  await say("Un");
  changed(null);
  changed({ agent: "range", folders: true, harness: false });
  changed({ agent: "autre", harness: true });
  await say("Deux");
  expect(opened).toHaveLength(1);

  changed({ agent: "range", folders: true, harness: true });
  await say("Trois");
  expect(close).toHaveBeenCalledTimes(1);
  expect(opened).toHaveLength(2);
  expect(opened[1]!.resumeSessionId).toBe("ses_1");
  expect(useAgents.getState().loaded[id]!.turns.map((turn) => turn.user.text)).toEqual(["Un", "Deux", "Trois"]);
  await say("Quatre");
  expect(opened).toHaveLength(2);
});
