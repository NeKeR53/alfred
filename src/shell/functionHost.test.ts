import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../lib/native");

import { invoke } from "../lib/native";
import type { ResolvedFunction, Snapshot } from "../lib/types";
import { ALFRED_MESSAGE } from "../sdk/protocol";
import { callFunction, cancelPassage, resetFunctionHosts } from "./functionHost";
import { useShell } from "./store";

const script: ResolvedFunction = {
  reference: "outils/saluer",
  module: "outils",
  id: "saluer",
  description: "",
  input: null,
  output: null,
  tool: true,
  missing: false,
  errors: [],
  uses: {},
  runtime: "bash",
};

beforeEach(() => {
  vi.mocked(invoke).mockReset();
  useShell.setState({ snapshot: { functions: [script] } as unknown as Snapshot });
});

it("confie un script à Alfred, sans cadre, avec son appelant", async () => {
  vi.mocked(invoke).mockResolvedValue({ message: "Bonjour Zoé" });
  await expect(callFunction("outils/saluer", { nom: "Zoé" }, "outils/accueil")).resolves.toEqual({
    message: "Bonjour Zoé",
  });
  expect(vi.mocked(invoke)).toHaveBeenCalledTimes(1);
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("functions.call", {
    function: "outils/saluer",
    input: { nom: "Zoé" },
    caller: "outils/accueil",
  });
  expect(document.querySelector("iframe")).toBeNull();
});

it("refuse un script pas encore écrit sans rien lancer", async () => {
  useShell.setState({ snapshot: { functions: [{ ...script, missing: true }] } as unknown as Snapshot });
  await expect(callFunction("outils/saluer", {}, "agent")).rejects.toBeDefined();
  expect(vi.mocked(invoke)).not.toHaveBeenCalled();
});

it("en données d’exemple, une fonction de connecteur rend son exemple sans être lancée", async () => {
  const connector: ResolvedFunction = {
    ...script,
    reference: "jira/lister",
    module: "jira",
    uses: { clients: ["jira"] },
  };
  useShell.setState({ snapshot: { functions: [connector], examples: ["jira"] } as unknown as Snapshot });
  vi.mocked(invoke).mockResolvedValue({ tickets: [] });
  await expect(callFunction("jira/lister", { projet: "ALF" }, "jira/tableau")).resolves.toEqual({ tickets: [] });
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("functions.example", {
    function: "jira/lister",
    input: { projet: "ALF" },
    caller: "jira/tableau",
  });
  // Un appelant en mode exemple y entraîne la fonction d’un module qui n’y est pas (dépendance).
  useShell.setState({ snapshot: { functions: [connector], examples: [] } as unknown as Snapshot });
  await callFunction("jira/lister", {}, "sprint/tableau", true);
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("functions.example", {
    function: "jira/lister",
    input: {},
    caller: "sprint/tableau",
  });
});

it("en données d’exemple, un script sans service est lancé avec l’indicateur", async () => {
  useShell.setState({ snapshot: { functions: [script], examples: ["outils"] } as unknown as Snapshot });
  vi.mocked(invoke).mockResolvedValue(null);
  await callFunction("outils/saluer", {}, "outils/accueil");
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("functions.call", {
    function: "outils/saluer",
    input: {},
    caller: "outils/accueil",
    examples: true,
  });
});

describe("comptes de la page qui appelle", () => {
  it("vont aux fonctions de son module tels quels, et à celles d’une dépendance sous leur propre nom", async () => {
    const { accountsFor } = await import("./functionHost");
    const accounts = { jira: "acme", "atlassian/confluence": "wiki" };
    expect(accountsFor("suivi", "suivi", accounts)).toEqual({ jira: "acme", "atlassian/confluence": "wiki" });
    expect(accountsFor("atlassian", "suivi", accounts)).toEqual({ confluence: "wiki" });
    expect(accountsFor("autre", "suivi", accounts)).toEqual({});
    expect(accountsFor("suivi", "suivi", undefined)).toEqual({});
  });
});

describe("écoute en continu", () => {
  const listen: ResolvedFunction = {
    ...script,
    reference: "chat/ecouter",
    module: "chat",
    id: "ecouter",
    runtime: "ts",
  };
  const frames = () => [...document.querySelectorAll<HTMLIFrameElement>("iframe[aria-hidden='true']")];
  const from = (frame: HTMLIFrameElement, name: string, payload: unknown = null) =>
    window.dispatchEvent(
      new MessageEvent("message", {
        data: { alfred: ALFRED_MESSAGE, kind: "event", name, payload },
        source: frame.contentWindow,
      }),
    );
  /** Le numéro du dernier appel que la coquille a posté au cadre. */
  async function asked(frame: HTMLIFrameElement, posted: { mock: { calls: unknown[][] } }) {
    from(frame, "ready");
    return vi.waitFor(() => {
      const last = posted.mock.calls.at(-1)?.[0] as { payload: { callId: string } } | undefined;
      expect(last).toBeDefined();
      return last?.payload.callId as string;
    });
  }
  const lines = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === "journal.record");

  beforeEach(() => {
    resetFunctionHosts();
    vi.mocked(invoke).mockImplementation(async (command: string) =>
      command === "pages.frameKey" ? { key: "cle" } : null,
    );
    useShell.setState({
      snapshot: { functions: [listen] } as unknown as Snapshot,
      info: { pageBase: "http://127.0.0.1:1" } as never,
    });
  });

  it("a son cadre, gardé d’un passage à l’autre ; sa ligne de Journal part avant la réponse", async () => {
    const first = callFunction("chat/ecouter", {}, "automatisation", false, {}, { passage: "e1" });
    const [frame] = frames() as [HTMLIFrameElement];
    // L’adresse posée donne au cadre une autre fenêtre.
    await vi.waitFor(() => expect(frame.src).toContain("key=cle"));
    const posted = vi.spyOn(frame.contentWindow as Window, "postMessage");
    let written: () => void = () => undefined;
    vi.mocked(invoke).mockImplementation(async (command: string) =>
      command === "journal.record" ? new Promise<void>((resolve) => (written = resolve)) : null,
    );
    from(frame, "result", { callId: await asked(frame, posted), output: { idle: true } });
    await vi.waitFor(() => expect(lines()).toHaveLength(1));
    expect(lines()[0]?.[1]).toMatchObject({ passage: "e1", subject: "chat/ecouter", ok: true });
    // Le cœur doit tenir la ligne avant de savoir si le passage était vide.
    expect(await Promise.race([first, Promise.resolve("attend")])).toBe("attend");
    written();
    await expect(first).resolves.toEqual({ idle: true });
    void callFunction("chat/ecouter", {}, "automatisation", false, {}, { passage: "e1" }).catch(() => undefined);
    expect(frames()).toEqual([frame]);
  });

  it("d’une planification rapprochée, seul l’échec s’écrit au Journal", async () => {
    vi.mocked(invoke).mockClear();
    const first = callFunction("chat/ecouter", {}, "planification", false, {}, { quiet: true });
    const [frame] = frames() as [HTMLIFrameElement];
    await vi.waitFor(() => expect(frame.src).toContain("key=cle"));
    const posted = vi.spyOn(frame.contentWindow as Window, "postMessage");
    from(frame, "result", { callId: await asked(frame, posted), output: { relances: 0 } });
    await expect(first).resolves.toEqual({ relances: 0 });
    expect(lines()).toHaveLength(0);
    posted.mockClear();
    const second = callFunction("chat/ecouter", {}, "planification", false, {}, { quiet: true });
    from(frame, "result", { callId: await asked(frame, posted), error: { message: "Le service ne répond pas." } });
    await expect(second).rejects.toBeDefined();
    expect(lines()).toHaveLength(1);
    expect(lines()[0]?.[1]).toMatchObject({ ok: false });
  });

  it("coupée par le cœur, elle ferme son cadre et laisse les autres appels", async () => {
    const heard = callFunction("chat/ecouter", {}, "automatisation", false, {}, { passage: "e1" });
    const other = callFunction("chat/ecouter", {}, "chat/accueil");
    expect(frames()).toHaveLength(2);
    cancelPassage({ passage: "e1" });
    await expect(heard).rejects.toBeDefined();
    const [left] = frames() as [HTMLIFrameElement];
    expect(frames()).toHaveLength(1);
    const posted = vi.spyOn(left.contentWindow as Window, "postMessage");
    from(left, "result", { callId: await asked(left, posted), output: "là" });
    await expect(other).resolves.toBe("là");
    cancelPassage(null);
    expect(frames()).toHaveLength(1);
  });
});
