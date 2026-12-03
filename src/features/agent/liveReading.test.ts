import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Turn, TurnItem } from "./model";

vi.hoisted(() => {
  // La coquille lit le thème du système dès son chargement, et jsdom n’a pas `matchMedia`.
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

const add = vi.hoisted(() => vi.fn((_text: string) => Promise.resolve()));
vi.mock("../voice/api", async (original) => ({
  ...(await original<typeof import("../voice/api")>()),
  beginStreamedSpeech: () => Promise.resolve(),
  addStreamedSpeech: add,
  endStreamedSpeech: () => Promise.resolve(),
}));

const { completeSentences, finishReading, readAlong } = await import("./liveReading");

it("ne garde que les phrases complètes, et jamais un bloc de code encore ouvert", () => {
  expect(completeSentences("Je regarde vos factures. Il y en a")).toBe("Je regarde vos factures.");
  expect(completeSentences("Bonjour")).toBe("");
  expect(completeSentences("Fini !\nEnsuite")).toBe("Fini !\n");
  expect(completeSentences("Voici le code. ```ts\nconst a = 1;")).toBe("Voici le code.");
  expect(completeSentences("Prix : 3.50 euros. Merci")).toBe("Prix : 3.50 euros.");
});

describe("envoi à la synthèse", () => {
  const message = (id: string, content: string): TurnItem => ({ kind: "message", id, content });
  const tool = {
    kind: "activity",
    id: "a",
    activityKind: "tool",
    title: "Lecture",
    status: "running",
  } as unknown as TurnItem;
  const turn = (id: string, ...items: TurnItem[]) =>
    ({ id, user: { spoken: true }, status: "running", items }) as unknown as Turn;
  const settle = () => new Promise((done) => setTimeout(done));

  beforeEach(() => add.mockClear());

  it("une phrase finie part avec son espace : elle n’attend pas la suite", async () => {
    readAlong("c1", turn("t1", message("m", "Bonjour. Je regarde. En")));
    await settle();
    expect(add.mock.calls.map(([text]) => text)).toEqual([" Bonjour. Je regarde. "]);
  });

  it("un message suivi d’un outil est dit en entier, sans attendre le message suivant", async () => {
    readAlong("c2", turn("t2", message("m", "Bonjour. Je regarde.")));
    readAlong("c2", turn("t2", message("m", "Bonjour. Je regarde."), tool));
    readAlong("c2", turn("t2", message("m", "Bonjour. Je regarde."), tool));
    await settle();
    expect(add.mock.calls.map(([text]) => text)).toEqual([" Bonjour. ", " Je regarde.\n"]);
  });

  it("un message coupé en pleine phrase par une activité continue sans perte", async () => {
    readAlong("c3", turn("t3", message("m", "Bonjour. Je reg"), tool));
    readAlong("c3", turn("t3", message("m", "Bonjour. Je regarde."), tool));
    finishReading("c3", turn("t3", message("m", "Bonjour. Je regarde."), tool, message("n", "Voilà")), "done");
    await settle();
    expect(add.mock.calls.map(([text]) => text)).toEqual([" Bonjour. ", " Je regarde.\n", " Voilà\n"]);
  });
});
