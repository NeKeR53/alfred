import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));

import type { AgentTrace } from "../roster/traces";
import type { Conversation, ConversationHeader, ConversationRuntime } from "./model";
import { passagesOf } from "./passages";
import { render } from "./socle.test-helper";
import { Transcript } from "./Transcript";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };
const base = {
  provider: "codex" as const,
  cwd: "/espace",
  autonomy: "workspace" as const,
  createdAt: 1_000,
  updatedAt: 1_000,
  archived: false,
  unread: false,
  started: true,
};
const thread: Conversation = { ...base, id: "fil-mails", title: "Mails", agent: "mails", thread: true, turns: [] };
const run = {
  ...base,
  id: "auto-1",
  title: "Relevé des mails · automatisation",
  agent: "mails",
  lastStatus: "running",
  origin: { reference: "automation:releve", title: "l’automatisation « Relevé des mails »" },
} as ConversationHeader;

beforeEach(() => {
  native.invoke.mockReset();
});

it("un passage d’automatisation en cours se nomme et s’arrête depuis le fil (AP-66)", async () => {
  native.invoke.mockResolvedValue({ stopped: true });
  render(<Transcript conversation={thread} runtime={idle} work={[run]} />);
  fireEvent.click(screen.getByRole("button", { name: "Arrêter Relevé des mails · automatisation" }));
  await waitFor(() =>
    expect(native.invoke).toHaveBeenCalledWith("automations.stop", { id: "releve", conversation: "auto-1" }),
  );
  expect(native.invoke).not.toHaveBeenCalledWith("pill.activities.stopTask", expect.anything());
});

it("une tâche confiée s’arrête par sa conversation (AP-66)", async () => {
  native.invoke.mockResolvedValue({ stopped: true });
  const task = {
    ...run,
    id: "tache-1",
    title: "Trier · délégué",
    taskKey: "Trier",
    parent: "fil-alfred",
    origin: undefined,
  } as ConversationHeader;
  render(<Transcript conversation={thread} runtime={idle} work={[task]} />);
  fireEvent.click(screen.getByRole("button", { name: "Arrêter Trier" }));
  await waitFor(() =>
    expect(native.invoke).toHaveBeenCalledWith("pill.activities.stopTask", { conversation: "tache-1" }),
  );
});

it("un travail fini n’est jamais dit « en cours », même pas encore relu (AP-66)", () => {
  native.invoke.mockReturnValue(new Promise(() => undefined));
  render(<Transcript conversation={thread} runtime={idle} work={[{ ...run, lastStatus: "done" }]} />);
  expect(screen.queryByText(/en cours/i)).toBeNull();
  expect(screen.queryByRole("button", { name: /^Arrêter/ })).toBeNull();
});

it("un passage sans conversation se voit et s’arrête aussi (AP-66)", async () => {
  native.invoke.mockResolvedValue({ stopped: true });
  const passages = [{ id: "tri", name: "Tri", trigger: "planning", startedAt: 1_000 }];
  render(<Transcript conversation={thread} runtime={idle} passages={passages} />);
  expect(screen.getByText("planning")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /^Arrêter Tri/ }));
  await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("automations.stop", { id: "tri" }));
});

it("chaque passage va au fil de son responsable, une seule fois (AP-66)", () => {
  const item = (id: string, owner: string | undefined, lastConversation: string | null, running = true) => ({
    id,
    name: id,
    running,
    owner,
    lastRunAt: "2026-12-21T08:00:00Z",
    lastTrigger: "planning",
    lastConversation,
  });
  const items = [
    item("etapes", "mails", null),
    item("agent", "mails", "auto-1"),
    item("alfred", undefined, null),
    item("fini", "mails", null, false),
  ];
  const ids = (agent: string) => passagesOf(items, agent, [run]).map(({ id }) => id);
  expect(ids("mails")).toEqual(["etapes"]);
  expect(ids("alfred")).toEqual(["alfred"]);
});

it("une phrase dite à voix haute se lit dans le fil d’Alfred, avec son origine (AP-66)", () => {
  const trace: AgentTrace = {
    id: "v1",
    at: 2_000,
    kind: "spoken",
    from: "mails",
    fromName: "Mails",
    to: "user",
    toName: "vous, à voix haute",
    text: "Mails : 3 mails attendent une réponse.",
    source: "Automatisation « Relevé des mails »",
  };
  render(<Transcript conversation={{ ...thread, agent: "alfred" }} runtime={idle} traces={[trace]} />);
  expect(screen.getByText("Mails : 3 mails attendent une réponse.")).toBeTruthy();
  expect(screen.getByText("Automatisation « Relevé des mails »")).toBeTruthy();
});
