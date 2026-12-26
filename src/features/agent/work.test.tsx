/** Travail d’un sous-agent ouvert au centre (AP-142). */
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ConversationTracking } from "./AgentPage";
import "./panel/AgentActivity";
import "./WorkView";
import { useComposerDrafts } from "./drafts";
import type { AgentTask } from "./harness";
import type { Conversation, UserMessage } from "./model";
import { useWorkView } from "./openedWork";
import { findConversationTitle, MainAgentPage, render } from "./socle.test-helper";
import { useAgents } from "./store";
import type { TaskCourse } from "./taskCourse";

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
vi.mock("./harness", async (original) => ({
  ...(await original<typeof import("./harness")>()),
  listModels: vi.fn(async () => []),
}));

const thread: Conversation = {
  id: "c1",
  title: "Alfred",
  thread: true,
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: 1_000,
  updatedAt: 1_000,
  archived: false,
  unread: false,
  started: true,
  turns: [
    {
      id: "t1",
      user: { text: "Relis le module", attachments: [], contexts: [] },
      items: [
        {
          kind: "activity",
          id: "outil-1",
          activityKind: "agent",
          title: "Agent · délégation",
          detail: "Relire le module",
          status: "completed",
          occurredAt: 1_000,
        },
        { kind: "message", id: "m1", content: "Je l’ai confié." },
      ],
      status: "done",
      startedAt: 1_000,
      endedAt: 2_000,
    },
  ],
};

const work = (patch: Partial<AgentTask> = {}): AgentTask => ({
  taskId: "a1",
  kind: "agent",
  title: "Relire le module",
  background: true,
  status: "running",
  startedAt: Date.now() - 5_000,
  stoppable: true,
  detail: "Relis tout le module.",
  itemId: "outil-1",
  ...patch,
});

const tool = (itemId: string, detail: string) =>
  ({ type: "activity", itemId, kind: "command", title: "Commande", detail, status: "completed" }) as const;

const realSend = useAgents.getState().send;
const realLoad = useAgents.getState().load;
const realStop = useAgents.getState().stopTask;
let saved: () => Promise<AgentTask[]>;
let stored: () => Promise<TaskCourse>;

beforeEach(() => {
  sessionStorage.clear();
  saved = async () => [];
  stored = async () => ({ items: [], cut: false });
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "conversations.list") return [{ ...thread, turns: undefined }];
    if (command === "conversations.get") {
      if (args.id !== "c1") return null;
      // Comme le cœur : les travaux gardés accompagnent la lecture.
      try {
        return { ...structuredClone(thread), savedTasks: await saved() };
      } catch (error) {
        return { ...structuredClone(thread), savedTasksError: (error as Error).message };
      }
    }
    if (command === "settings.getMany") return Object.fromEntries((args.keys as string[]).map((key) => [key, null]));
    if (command === "roster.panel")
      return { agent: args.agent, exchanges: { items: [] }, notebook: { notes: 0 }, activity: { days: 7, turns: 0 } };
    if (command === "agents.taskList") return saved();
    if (command === "agents.taskCourse") return stored();
    return null;
  });
  useNotifications.setState({ items: [], toasts: [] });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    view: { kind: "agent" },
  });
  useWorkView.setState({ opened: undefined });
  useComposerDrafts.setState({ drafts: {} });
  useAgents.setState({ loaded: {}, headers: [], runtime: {}, activeId: null, ready: false, load: realLoad });
});

afterEach(() => {
  cleanup();
  useAgents.setState({ send: realSend, stopTask: realStop });
});

async function show() {
  render(
    <>
      <MainAgentPage />
      <aside aria-label="Détail">
        <ConversationTracking withList={false} />
      </aside>
    </>,
  );
  await findConversationTitle("Alfred");
  await screen.findByText("Je l’ai confié.");
}

function receive(patch: { tasks?: AgentTask[]; course?: TaskCourse }) {
  act(() =>
    useAgents.setState((state) => {
      const runtime = state.runtime.c1 ?? { status: "idle" as const, approvals: [], questions: [], queued: [] };
      return {
        runtime: {
          ...state.runtime,
          c1: {
            ...runtime,
            ...(patch.tasks ? { tasks: Object.fromEntries(patch.tasks.map((task) => [task.taskId, task])) } : {}),
            ...(patch.course ? { courses: { a1: patch.course } } : {}),
          },
        },
      };
    }),
  );
}

const row = () =>
  within(screen.getByLabelText("Détail")).findByRole("button", { name: "Relire le module" }, { timeout: 3_000 });
const back = () => screen.getByRole("button", { name: "Alfred : revenir au fil" });
const inThread = () => screen.queryByRole("button", { name: "Alfred : revenir au fil" }) === null;
const field = () => screen.getByRole("textbox", { name: /^Message à / });

describe("travail au centre", () => {
  it("s’ouvre depuis le suivi, se suit en direct, s’arrête et rend le fil avec son brouillon", async () => {
    const user = userEvent.setup();
    const stopTask = vi.fn(async () => undefined);
    useAgents.setState({ stopTask });
    await show();
    await user.type(field(), "brouillon du fil");
    receive({ tasks: [work()] });
    fireEvent.click(await row());
    expect(await screen.findByRole("button", { name: "Mission" })).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("Je l’ai confié.")).toBeNull();
    // La saisie du travail a son propre brouillon.
    expect(field()).not.toHaveTextContent("brouillon du fil");

    receive({ course: { cut: false, items: [{ type: "text", itemId: "x1", content: "Je lis le module." }] } });
    expect(await screen.findByText("Je lis le module.")).toBeInTheDocument();
    receive({
      course: {
        cut: false,
        items: [
          { type: "text", itemId: "x1", content: "Je lis le module." },
          tool("o1", "cat module.json"),
          { type: "text", itemId: "x2", content: "Tout est en ordre." },
        ],
      },
    });
    // Sans hauteur (jsdom), le relevé virtualisé ne rend que le début et le dernier élément.
    expect(await screen.findByText("cat module.json")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Arrêter" }));
    expect(stopTask).toHaveBeenCalledWith("c1", "a1");

    // Fini : le compte rendu est le dernier texte, lu une seule fois.
    receive({ tasks: [work({ status: "completed", endedAt: Date.now(), result: "Tout est en ordre." })] });
    expect(await screen.findAllByText("Tout est en ordre.")).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "Arrêter" })).toBeNull();

    fireEvent.click(back());
    expect(await screen.findByText("Je l’ai confié.")).toBeInTheDocument();
    expect(field()).toHaveTextContent("brouillon du fil");
  });

  it("s’ouvre depuis la ligne du fil", async () => {
    const user = userEvent.setup();
    await show();
    receive({ tasks: [work()] });
    await user.click(screen.getByRole("button", { name: /1 outil exécuté/ }));
    const lines = await screen.findByRole("list", { name: /1 outil exécuté/ });
    await user.click(within(lines).getByRole("button", { expanded: false }));
    await user.click(await screen.findByRole("button", { name: "Ouvrir l'agent" }));
    expect(await screen.findByRole("button", { name: "Mission" })).toBeInTheDocument();
  });

  it("se relit après un redémarrage, avec son déroulé gardé", async () => {
    saved = async () => [work({ status: "completed", endedAt: Date.now(), result: "Rien à signaler." })];
    stored = async () => ({ cut: true, items: [tool("o1", "cat a.txt")] });
    await show();
    fireEvent.click(within(screen.getByLabelText("Détail")).getByRole("button", { name: /terminée/ }));
    fireEvent.click(await row());
    expect(await screen.findByText("Rien à signaler.")).toBeInTheDocument();
    expect(await screen.findByText("[… début de la sortie omis …]")).toBeInTheDocument();
    expect(screen.queryByText("Aucun déroulé")).toBeNull();
  });

  it("des travaux passés illisibles se disent, et se relisent", async () => {
    saved = () => Promise.reject(new Error("base illisible"));
    await show();
    await waitFor(() =>
      expect(useNotifications.getState().items.map((item) => item.title)).toContain("Travaux passés illisibles"),
    );
    saved = async () => [work({ status: "completed", endedAt: Date.now() })];
    await act(async () => useNotifications.getState().items[0]?.action?.run());
    await waitFor(() => expect(useAgents.getState().runtime.c1?.tasks?.a1?.status).toBe("completed"));
  });

  it("déroulé qui ne répond jamais : l’en-tête et la mission sont là", async () => {
    stored = () => new Promise(() => undefined);
    await show();
    receive({ tasks: [work({ status: "completed", endedAt: Date.now() })] });
    fireEvent.click(within(screen.getByLabelText("Détail")).getByRole("button", { name: /terminée/ }));
    fireEvent.click(await row());
    expect(await screen.findByRole("button", { name: "Mission" })).toBeInTheDocument();
    expect(back()).toBeInTheDocument();
    expect(screen.queryByText("Aucun déroulé")).toBeNull();
  });

  it("base en panne : un message et « Réessayer », jamais « aucun déroulé »", async () => {
    stored = () => Promise.reject(new Error("base verrouillée"));
    await show();
    receive({ tasks: [work({ status: "completed", endedAt: Date.now() })] });
    fireEvent.click(within(screen.getByLabelText("Détail")).getByRole("button", { name: /terminée/ }));
    fireEvent.click(await row());
    expect(await screen.findByText("base verrouillée")).toBeInTheDocument();
    expect(screen.queryByText("Aucun déroulé")).toBeNull();
    stored = async () => ({ cut: false, items: [{ type: "text", itemId: "x", content: "Relu." }] });
    fireEvent.click(screen.getByRole("button", { name: "Réessayer" }));
    expect(await screen.findByText("Relu.")).toBeInTheDocument();
    expect(screen.queryByText("base verrouillée")).toBeNull();
  });

  it("cent éléments gardés se lisent", async () => {
    await show();
    const items = Array.from({ length: 100 }, (_, index) => ({
      type: "text" as const,
      itemId: `x${index}`,
      content: `Pas ${index}.`,
    }));
    receive({ tasks: [work()], course: { cut: true, items } });
    fireEvent.click(await row());
    expect(await screen.findByText("Pas 99.")).toBeInTheDocument();
  });

  it("le message écrit depuis un travail part à l’agent avec son contexte, et le fil revient", async () => {
    const user = userEvent.setup();
    const send = vi.fn(async (_id: string, _message: UserMessage) => undefined);
    useAgents.setState({ send });
    await show();
    receive({ tasks: [work()] });
    fireEvent.click(await row());
    await screen.findByRole("button", { name: "Mission" });
    expect(screen.getByLabelText("Détail").ownerDocument.body.innerHTML).toContain(
      "Écrire à Alfred à propos de ce travail",
    );
    await user.type(field(), "Ajoute les tests.{Enter}");
    await waitFor(() => expect(send).toHaveBeenCalled());
    const [id, message] = send.mock.calls[0];
    expect(id).toBe("c1");
    expect(message.text).toBe("Ajoute les tests.");
    expect(message.contexts).toHaveLength(1);
    expect(message.contexts[0]?.hidden).toBe(true);
    expect(message.contexts[0]?.text).toContain("Titre : Relire le module\nIdentifiant : a1\nÉtat : en cours\n");
    expect(message.contexts[0]?.text).toContain("transmets-lui ses mots");
    expect(inThread()).toBe(true);
    expect(field()).toHaveTextContent("");
  });

  it("un envoi refusé rend le texte dans la saisie du travail et le dit", async () => {
    const user = userEvent.setup();
    useAgents.setState({ send: vi.fn(async () => Promise.reject(new Error("harnais fermé"))) });
    await show();
    receive({ tasks: [work()] });
    fireEvent.click(await row());
    await screen.findByRole("button", { name: "Mission" });
    await user.type(field(), "Ajoute les tests.{Enter}");
    await waitFor(() =>
      expect(useNotifications.getState().items.map((item) => item.title)).toContain("Message non envoyé"),
    );
    expect(back()).toBeInTheDocument();
    await waitFor(() => expect(field()).toHaveTextContent("Ajoute les tests."));
  });

  it("Échap ramène au fil, sauf si la saisie a du texte", async () => {
    const user = userEvent.setup();
    await show();
    receive({ tasks: [work()] });
    fireEvent.click(await row());
    await screen.findByRole("button", { name: "Mission" });
    await user.type(field(), "à garder");
    await user.keyboard("{Escape}");
    expect(back()).toBeInTheDocument();
    await user.clear(field());
    await waitFor(() => expect(field()).toHaveTextContent(""));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(inThread()).toBe(true));
  });
});
