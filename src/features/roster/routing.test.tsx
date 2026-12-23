import { act, fireEvent, renderHook, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  const listeners = new Map<string, (payload: unknown) => void>();
  return {
    invoke: vi.fn(),
    listeners,
    onNativeEvent: vi.fn((event: string, listener: (payload: unknown) => void) => {
      listeners.set(event, listener);
      return () => listeners.delete(event);
    }),
  };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));

import { forgetDomainStores } from "../../shell/domainStore";
import type { Conversation, ConversationRuntime, Turn } from "../agent/model";
import { render } from "../agent/socle.test-helper";
import { Transcript } from "../agent/Transcript";
import { placeRouting, type Routing, routingStore, useAlfredRouting } from "./routing";
import type { AgentTrace } from "./traces";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };
const MAILS = { id: "mails", name: "Mails" };
const AGENDA = { id: "agenda", name: "Agenda" };

const entry = (id: string, patch: Partial<Routing> = {}): Routing => ({
  id,
  at: 2_000,
  text: `Demande ${id}`,
  status: "doubt",
  proposed: MAILS,
  confidence: 0.6,
  error: null,
  examples: null,
  minExamples: null,
  choice: null,
  chosen: [],
  example: null,
  weight: null,
  same: null,
  refused: false,
  correction: null,
  turn: null,
  trace: null,
  rate: { same: 0, of: 0 },
  solo: { count: 0, corrected: 0 },
  ...patch,
});
const alone = (patch: Partial<Routing> = {}) =>
  entry("seule", {
    status: "solo",
    trace: "trace-mails",
    rate: { same: 14, of: 17 },
    solo: { count: 6, corrected: 1 },
    ...patch,
  });
const chosen = (patch: Partial<Routing> = {}) =>
  entry("t1", {
    turn: "t1",
    proposed: AGENDA,
    choice: "agenda",
    chosen: [AGENDA],
    example: "learned",
    weight: 1,
    same: true,
    rate: { same: 15, of: 18 },
    ...patch,
  });

const turn = (id: string, startedAt: number): Turn => ({
  id,
  user: { text: `Demande ${id}`, attachments: [], contexts: [] },
  items: [{ kind: "message", id: `${id}-m`, content: `Réponse ${id}` }],
  status: "done",
  startedAt,
  endedAt: startedAt + 500,
});
const thread: Conversation = {
  id: "fil-alfred",
  title: "Alfred",
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: 0,
  updatedAt: 0,
  archived: false,
  unread: false,
  started: true,
  thread: true,
  turns: [turn("t1", 1_000)],
};
const mission: AgentTrace = {
  id: "trace-mails",
  at: 2_001,
  kind: "mission",
  from: "alfred",
  fromName: "Alfred",
  to: "mails",
  toName: "Mails",
  text: "Confié à Mails",
};
const show = (...routing: Routing[]) =>
  render(<Transcript conversation={thread} runtime={idle} traces={[mission]} routing={routing} />);
const line = (name: string | RegExp) => screen.getByRole("button", { name });
/** Le détail : ses paires libellé et valeur, dans l’ordre. */
async function detail(name: string | RegExp) {
  fireEvent.click(line(name));
  const dialog = await screen.findByRole("dialog");
  const labels = within(dialog).getAllByRole("term");
  const values = within(dialog).getAllByRole("definition");
  return { dialog, rows: labels.map((label, index) => [label.textContent, values[index]?.textContent]) };
}

beforeEach(() => {
  native.invoke.mockReset();
  native.listeners.clear();
  forgetDomainStores();
});

describe("journal de l’aiguilleur dans le fil d’Alfred (AP-91)", () => {
  it("partie seule : les mots de l’utilisateur et la ligne, à la place de la trace", async () => {
    show(alone());
    expect(screen.getByText("Demande seule")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Alfred → Mails/ })).toBeNull();
    const { rows, dialog } = await detail("Aiguillé vers Mails · même choix qu’Alfred 14 fois sur 17");
    expect(rows).toEqual([
      ["Cette demande", "Confiée seul à Mails, sans attendre Alfred"],
      ["Vérification", "Aucune correction à ce jour"],
      ["Même choix qu’Alfred", "14 fois sur 17"],
      ["Confiées seul", "6 demandes, dont 1 corrigée"],
    ]);
    expect(within(dialog).getByText(/personne ne l’a vérifiée/)).toBeTruthy();
    // Alfred corrige l’aiguilleur, pas l’utilisateur : seul « Fermer » est à cliquer.
    expect(within(dialog).getAllByRole("button")).toHaveLength(1);
  });

  it("Alfred a choisi : la ligne va sous son tour, sans seconde bulle", async () => {
    show(chosen());
    expect(screen.getAllByText("Demande t1")).toHaveLength(1);
    const { rows } = await detail("Alfred a choisi Agenda · Laya hésitait");
    expect(rows).toEqual([
      ["L’aiguilleur", "Hésitait, penchait pour Agenda"],
      ["Exemple", "Appris"],
      ["Même choix qu’Alfred", "15 fois sur 18"],
    ]);
  });

  it("corrigée : ce qu’avait fait l’aiguilleur, et où Alfred l’a envoyée", async () => {
    show(
      alone({
        choice: "agenda",
        chosen: [AGENDA],
        example: "learned",
        weight: 3,
        same: false,
        correction: { by: { id: "alfred", name: "Alfred" }, to: [AGENDA], at: 3 },
        rate: { same: 15, of: 19 },
      }),
    );
    const { rows } = await detail("Corrigé par Alfred : Agenda, pas Mails · même choix 15 fois sur 19");
    expect(rows).toEqual([
      ["L’aiguilleur", "Avait confié la demande à Mails"],
      ["Alfred", "L’a reprise et confiée à Agenda"],
      ["Exemple", "Appris, avec un poids triple"],
      ["Même choix qu’Alfred", "15 fois sur 19"],
    ]);
  });

  it("à l’entraînement : le nombre d’exemples", async () => {
    show(chosen({ status: "training", chosen: [MAILS], examples: 12, minExamples: 25, rate: { same: 5, of: 8 } }));
    const { rows } = await detail("Alfred a choisi Mails · Laya apprend encore, 12 exemples sur 25");
    expect(rows).toEqual([
      ["L’aiguilleur", "12 sur 25 avant de pouvoir confier seul"],
      ["Exemple", "Appris"],
      ["Même choix qu’Alfred", "5 fois sur 8"],
    ]);
  });

  it("modèle en téléchargement : l’avancement du moment", () => {
    const waiting = {
      status: "downloading",
      proposed: null,
      example: "kept",
      same: null,
      rate: { same: 0, of: 0 },
    } as const;
    routingStore.set({
      entries: [],
      model: { status: "downloading", received: 300_000_000, total: 858_000_000 },
    });
    const { rerender } = show(chosen(waiting));
    expect(line("Alfred a choisi Agenda · Laya se télécharge · 300 Mo sur 858 Mo")).toBeTruthy();
    act(() => routingStore.set({ entries: [], model: { status: "missing", received: null, total: null } }));
    expect(line("Alfred a choisi Agenda · Laya absente")).toBeTruthy();
    // Alfred n’a pas fini : la ligne dit déjà où en est Laya.
    const open = { ...waiting, choice: null, chosen: [], example: null };
    rerender(<Transcript conversation={thread} runtime={idle} routing={[chosen(open)]} />);
    expect(line("Laissé à Alfred · Laya absente")).toBeTruthy();
  });

  it("à partir de 50 demandes vérifiées : un pourcentage", () => {
    show(alone({ rate: { same: 44, of: 50 } }));
    expect(line(/^Aiguillé vers Mails · même choix qu’Alfred 88\s% \(44 sur les 50 derniers\)$/)).toBeTruthy();
  });

  it("une panne se dit, et Alfred seul se dit autrement qu’un agent", async () => {
    show(
      chosen({
        status: "failed",
        error: "carte graphique perdue",
        proposed: null,
        choice: "alfred",
        chosen: [],
        example: "kept",
        same: null,
      }),
    );
    const { rows } = await detail("Laissé à Alfred · Laya en panne");
    expect(rows[0]).toEqual(["L’aiguilleur", "En panne : carte graphique perdue"]);
  });

  it("rendue à Alfred : la ligne quitte sa bulle et va sous le tour où il la reprend", () => {
    const back = alone({ turn: "t1", text: "Demande t1" });
    expect(placeRouting(thread.turns, [back]).alone).toEqual([]);
    expect(placeRouting([], [back]).alone).toEqual([back]);
    show(back);
    expect(screen.getAllByText("Demande t1")).toHaveLength(1);
    expect(line(/^Aiguillé vers Mails/)).toBeTruthy();
  });

  it("rendue, pas encore reprise : la ligne ne dit plus « Aiguillé »", () => {
    show(alone({ refused: true }));
    expect(line("Rendue par Mails, Alfred la reprend")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Aiguillé/ })).toBeNull();
  });

  it.each([
    [{ status: "alfred" }, "Laissé à Alfred · Laya en était sûre"],
    [{ status: "alfred", follows: true }, "Laissé à Alfred · suite de l’échange"],
    [{ status: "doubt" }, "Laissé à Alfred · Laya hésitait"],
    [{ status: "cold" }, "Laissé à Alfred · Laya démarrait"],
    [{ status: "slow" }, "Laissé à Alfred · Laya trop lente"],
    [{ status: "failed", error: "panne" }, "Laissé à Alfred · Laya en panne"],
    [{ status: "missing" }, "Laissé à Alfred · Laya absente"],
  ] as const)("dès l’envoi, sans attendre Alfred : %o (AP-120)", (patch, text) => {
    show(entry("t1", { turn: "t1", proposed: null, ...patch }));
    expect(line(text)).toBeTruthy();
    expect(screen.getAllByText("Demande t1")).toHaveLength(1);
  });

  it("une suite va à l’agent qui vient de parler, et la ligne le dit (AP-127)", async () => {
    show(alone({ follows: true }));
    const { rows } = await detail("Aiguillé vers Mails · suite de l’échange");
    expect(rows[0]).toEqual(["Cette demande", "La suite de ce que Mails venait de dire ou de montrer"]);
  });

  it("un geste fait par Laya : ses mots, le geste, et l’agent qui demandait (AP-120)", async () => {
    const gesture = entry("vas-y envoie", {
      status: "gesture",
      proposed: null,
      gesture: { id: "accord", agent: MAILS },
    });
    const { rerender } = show(gesture);
    expect(screen.getByText("Demande vas-y envoie")).toBeTruthy();
    const { rows } = await detail("Geste compris : accord · Mails");
    expect(rows).toEqual([
      ["Cette demande", "Lue et faite par Laya, sans tour d’agent"],
      ["Pour", "Mails"],
    ]);
    rerender(<Transcript conversation={thread} runtime={idle} routing={[{ ...gesture, refused: true }]} />);
    expect(await screen.findByText("Geste repris : accord · Mails")).toBeTruthy();
  });

  it("un journal qui ne répond jamais ne retient pas le fil : la trace reste", () => {
    native.invoke.mockReturnValue(new Promise(() => undefined));
    const journal = renderHook(() => useAlfredRouting(true));
    expect(native.invoke).toHaveBeenCalledWith("learned.journal", { limit: 100 });
    show(...journal.result.current);
    expect(screen.getByText("Réponse t1")).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Alfred → Mails/ })).toBeTruthy();
  });

  it("une lecture en panne garde les lignes ; une ligne inchangée garde son objet", async () => {
    const model = { status: "ready", received: null, total: null };
    native.invoke.mockResolvedValueOnce({ entries: [alone(), entry("b")], model });
    const other = renderHook(() => useAlfredRouting(false));
    expect(native.invoke).not.toHaveBeenCalled();
    other.unmount();
    const { result } = renderHook(() => useAlfredRouting(true));
    await waitFor(() => expect(result.current).toHaveLength(2));
    const before = result.current;
    const again = async () => {
      vi.useFakeTimers();
      act(() => native.listeners.get("learned:journal")?.(null));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1_100);
      });
      vi.useRealTimers();
    };
    native.invoke.mockRejectedValueOnce(new Error("journal illisible"));
    await again();
    expect(result.current).toBe(before);
    expect(routingStore.useStore.getState().error).toContain("journal illisible");
    native.invoke.mockResolvedValueOnce({ entries: [alone(), entry("b", { refused: true })], model });
    await again();
    expect(result.current[0]).toBe(before[0]);
    expect(result.current[1]).not.toBe(before[1]);
  });
});
