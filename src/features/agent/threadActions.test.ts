import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: vi.fn(async () => null),
  onNativeEvent: vi.fn(async () => () => undefined),
}));

import { rosterStore } from "../roster/store";
import { useAgents } from "./store";
import { ensureThread } from "./threadActions";

const mails = { id: "mails", name: "Mails", mission: "", instructions: "", skills: ["olk"], withoutAsking: ["espace"] };

beforeEach(() => {
  useAgents.setState({ headers: [], loaded: {}, ready: true });
  rosterStore.useStore.setState({ data: { agents: [mails], alerts: {} } } as never);
});

it("AP-68 : « Écrire dans son dossier » sur la fiche n’enlève rien, le fil prend le mode d’Alfred", async () => {
  const id = await ensureThread("mails");
  expect(useAgents.getState().loaded[id]?.autonomy).toBe(useAgents.getState().defaults.autonomy);
  expect(useAgents.getState().loaded[id]?.autonomy).not.toBe("workspace");
});

it("AP-68 : le mode du fil d’Alfred vaut pour un nouvel agent, pas une limite posée sur Alfred seul", async () => {
  const alfred = await ensureThread();
  useAgents.getState().update(alfred, { autonomy: "auto" });
  const total = await ensureThread("mails");
  expect(useAgents.getState().loaded[total]?.autonomy).toBe("auto");
  useAgents.getState().update(alfred, { autonomy: "strict" });
  const other = await ensureThread("veille");
  expect(useAgents.getState().loaded[other]?.autonomy).toBe("ask");
});
