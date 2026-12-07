import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

const core = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  const core = {
    /** Flux d’événements du pont : ce que le cœur réussit à remettre à cette interface. */
    deliver: (_name: string, _payload?: unknown) => {},
    calls: [] as string[],
    answers: {} as Record<string, (args: Record<string, unknown>) => unknown>,
  };
  class Source {
    onmessage?: (message: { data: string }) => void;
    constructor() {
      core.deliver = (name, payload = null) => this.onmessage?.({ data: JSON.stringify({ name, payload }) });
    }
  }
  vi.stubGlobal("EventSource", Source);
  vi.stubGlobal("fetch", async (_url: string, init: { body: string }) => {
    const { command, args } = JSON.parse(init.body);
    core.calls.push(command);
    const answer = await core.answers[command]?.(args);
    return { json: async () => ({ ok: answer ?? null }) };
  });
  return core;
});

import type { ResolvedPage, Snapshot } from "../lib/types";
import { createDomainStore, GROUP_MAX_WAIT, useRetain } from "./domainStore";
import { stateHub } from "./functionHost";
import { PageFrame } from "./PageFrame";
import { ShellServices } from "./services";
import { useShell } from "./store";

const page = { reference: "notes/liste", module: "notes", id: "liste", title: "Notes", uses: {} } as ResolvedPage;
const space = (name: string, code = "a") =>
  ({
    path: "/espaces/taff",
    name,
    sections: [],
    settingsPages: [],
    functions: [],
    modules: [{ id: "notes", name: "Notes", code, requires: [] }],
  }) as unknown as Snapshot;

let jobs = ["Import"];
const jobsStore = createDomainStore({
  name: "tâches",
  read: async () => {
    const { invoke } = await import("../lib/native");
    return invoke<string[]>("jobs.list");
  },
  events: ["jobs:changed"],
});

function Screen() {
  useRetain(jobsStore);
  const shown = jobsStore.useStore((state) => state.data);
  const name = useShell((state) => state.snapshot?.name);
  return (
    <>
      <h1>{name}</h1>
      <p>{shown?.join(", ")}</p>
      <textarea aria-label="Note" />
      <PageFrame page={page} kind="page" />
      <ShellServices />
    </>
  );
}

afterEach(() => stateHub.clear());

const question = (requestId: string, label: string) => ({
  name: "permission:ask",
  payload: { requestId, subject: { kind: "page", module: "notes", reference: "notes/liste" }, resource: "x", label },
});

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

it("un retard sur le cœur rend la question perdue et relit ce qui est affiché, sans recharger ni boucler", async () => {
  let snapshot = space("Taff");
  let state = 1;
  let waiting: unknown[] = [];
  core.answers = {
    "pages.frameKey": () => ({ key: "cle" }),
    "app.info": () => ({ version: "test", pageBase: "alfred-page://localhost" }),
    "space.restore": () => snapshot,
    "space.snapshot": () => snapshot,
    "jobs.list": () => jobs,
    "frame.states.subscribe": () => ({ id: "abonnement" }),
    "frame.states.get": () => ({ value: state, empty: false, deps: ["notes/total"] }),
    "ui.waiting": (args) => (args.name ? [] : waiting),
    "ui.claim": () => false,
  };
  await useShell.getState().start();
  render(<Screen />);
  const pushed: unknown[] = [];
  stateHub.watch({ kind: "page", module: "notes", reference: "notes/liste" }, { name: "total" }, (push) =>
    pushed.push(push.data),
  );
  await screen.findByText("Import");
  await waitFor(() => expect(pushed.at(-1)).toBe(1));
  const note = screen.getByLabelText("Note");
  await userEvent.type(note, "brouillon en cours");
  await waitFor(() => expect(document.querySelector("iframe")).not.toBeNull());
  const frame = document.querySelector("iframe");
  const source = frame?.getAttribute("src");
  // Une question déjà affichée, que le cœur tranchera sans que cette interface l’apprenne.
  core.deliver("permission:ask", question("ancienne", "le client Ancien").payload);
  await screen.findByText(/Autoriser l’accès au client Ancien/);

  // Perdu : l’espace renommé, une tâche, un état, l’ancienne question tranchée, une nouvelle, une fonction à exécuter.
  snapshot = space("Taff renommé");
  jobs = ["Import", "Export"];
  state = 2;
  waiting = [question("nouvelle", "le client Jira"), { name: "function:call", payload: { requestId: "fonction" } }];
  await wait(300);
  core.calls.length = 0;
  // Le retard dure : beaucoup d’annonces.
  for (let at = 0; at < 50; at++) core.deliver("events:lagged", { missed: 100 });

  await screen.findByText(/Autoriser l’accès au client Jira/);
  expect(screen.queryByText(/client Ancien/)).toBeNull();
  await screen.findByText("Import, Export");
  expect(screen.getByRole("heading", { name: "Taff renommé", hidden: true })).toBeTruthy();
  await waitFor(() => expect(pushed.at(-1)).toBe(2));
  // Sa saisie et sa page sont intactes.
  expect((note as HTMLTextAreaElement).value).toBe("brouillon en cours");
  expect(document.querySelector("iframe")).toBe(frame);
  expect(frame?.getAttribute("src")).toBe(source);
  // Budget : une lecture par sujet, quel que soit le nombre d’annonces.
  const counted = (command: string) => core.calls.filter((call) => call === command).length;
  const budget = ["ui.waiting", "space.snapshot", "jobs.list", "frame.states.get", "modules.setup", "ui.claim"];
  await wait(300);
  expect(budget.map(counted)).toEqual([1, 1, 1, 1, 1, 1]);
  expect(core.calls.filter((call) => !budget.includes(call))).toEqual([]);

  // Le retard continue, les mêmes demandes attendent : une relecture par seconde au plus, rien de doublé.
  core.calls.length = 0;
  const started = Date.now();
  while (Date.now() - started < GROUP_MAX_WAIT * 2.5) {
    core.deliver("events:lagged", { missed: 100 });
    await wait(20);
  }
  expect(counted("ui.waiting")).toBeGreaterThanOrEqual(1);
  for (const command of budget) expect(counted(command), command).toBeLessThanOrEqual(3);
  expect(counted("ui.claim")).toBe(0);
  // L’annonce de la question, encore en route, arrive enfin : elle n’est pas posée deux fois.
  core.deliver("permission:ask", question("nouvelle", "le client Jira").payload);
  await userEvent.click(screen.getByRole("button", { name: "Autoriser" }));
  await waitFor(() => expect(screen.queryByText(/client Jira/)).toBeNull());

  // Le code du module a changé pendant un autre retard : la relecture complète habituelle prend le relais.
  waiting = [];
  snapshot = space("Taff renommé", "b");
  const { revision } = useShell.getState();
  core.deliver("events:lagged", { missed: 1 });
  await waitFor(() => expect(useShell.getState().revision).toBe(revision + 1), { timeout: 6_000 });
  expect((note as HTMLTextAreaElement).value).toBe("brouillon en cours");
}, 20_000);
