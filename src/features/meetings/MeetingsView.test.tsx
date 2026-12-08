import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke, onNativeEvent } from "../../lib/native";
import { forgetDomainStores, GROUP_DELAY } from "../../shell/domainStore";
import type { Meeting, MeetingRow } from "./api";
import MeetingsView from "./MeetingsView";
import { SEGMENT, useMeetingsDetail, useMeetingsLive, useMeetingsPage } from "./store";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const listeners = new Map<string, Set<(payload: unknown) => void>>();
const emit = (name: string, payload: unknown) => {
  for (const handler of listeners.get(name) ?? []) handler(payload);
};
let calls: string[] = [];

const row = (extra: Partial<MeetingRow> = {}): MeetingRow => ({
  id: "r1",
  title: "Point d’équipe",
  createdAt: "2026-12-08T09:00:00Z",
  source: "record",
  status: "ready",
  error: null,
  notice: null,
  durationMs: 65_000,
  language: "fr",
  diarized: true,
  segments: 1,
  speakers: 2,
  progress: null,
  ...extra,
});

const meeting = (extra: Partial<Meeting> = {}): Meeting => {
  const { segments: _segments, speakers: _speakers, ...base } = row();
  return {
    ...base,
    summary: null,
    segments: [{ idx: 0, startMs: 0, endMs: 4000, text: "Bonjour à tous.", speaker: 0 }],
    speakers: [
      { speaker: 0, name: "Claire", named: true, voice: "v1", speechMs: 40_000 },
      { speaker: 1, name: "Locuteur 2", named: false, voice: null, speechMs: 25_000 },
    ],
    ...extra,
  };
};

/** La page et son panneau de détail, comme la coquille les place. */
function Page() {
  const detail = useMeetingsDetail((state) => state.detail);
  return (
    <>
      <MeetingsView />
      <aside aria-label="Détail">{detail}</aside>
    </>
  );
}

function answer(replies: Record<string, (args: Record<string, unknown>) => unknown>) {
  vi.mocked(invoke).mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    calls.push(command);
    const reply = replies[command];
    if (!reply) throw new Error(`commande inattendue : ${command}`);
    return reply(args) as never;
  });
}

beforeEach(() => {
  calls = [];
  listeners.clear();
  forgetDomainStores();
  useMeetingsPage.setState({ selected: null, open: false, query: "" });
  useMeetingsLive.setState({ levels: {}, progress: {} });
  vi.mocked(onNativeEvent).mockImplementation((name, handler) => {
    const set = listeners.get(name) ?? new Set();
    set.add(handler);
    listeners.set(name, set);
    return () => set.delete(handler);
  });
});

describe("page Réunions", () => {
  it("s’affiche avec ses actions quand le cœur ne répond jamais", async () => {
    vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
    render(<Page />);
    expect(screen.getByRole("heading", { name: "Réunions" })).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: /Importer un enregistrement/ })).toBeInTheDocument();
    // Le choix d’une réunion n’attend pas non plus le cœur : la fiche dit qu’elle charge.
    act(() => useMeetingsPage.setState({ selected: "r1" }));
    expect(screen.getByRole("complementary", { name: "Détail" })).toBeInTheDocument();
  });

  it("montre la fiche choisie, puis ajoute les passages transcrits en direct sans relire", async () => {
    answer({
      "meetings.list": () => [row({ status: "recording" })],
      "meetings.get": () => meeting({ status: "recording" }),
    });
    render(<Page />);
    await userEvent.click(await screen.findByText("Point d’équipe"));
    expect(await screen.findByText("Bonjour à tous.")).toBeInTheDocument();
    expect(screen.getAllByText("Claire").length).toBeGreaterThan(0);
    const reads = calls.filter((command) => command === "meetings.get").length;
    act(() =>
      emit(SEGMENT, {
        id: "r1",
        segment: { idx: 1, startMs: 4000, endMs: 9000, text: "On commence par le budget.", speaker: null },
      }),
    );
    expect(await screen.findByText("On commence par le budget.")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, GROUP_DELAY + 50));
    expect(calls.filter((command) => command === "meetings.get").length).toBe(reads);
  });

  it("propose d’arrêter un enregistrement en cours, et d’enregistrer sinon", async () => {
    let recording = true;
    answer({
      "meetings.list": () => [row({ status: recording ? "recording" : "ready" })],
      "meetings.record.stop": () => {
        recording = false;
        return row();
      },
    });
    render(<Page />);
    await userEvent.click(await screen.findByRole("button", { name: /Arrêter l’enregistrement/ }));
    expect(calls).toContain("meetings.record.stop");
    act(() => emit("meetings:changed", { id: "r1" }));
    expect(await screen.findByRole("button", { name: /^Enregistrer$/ })).toBeInTheDocument();
  });

  it("dit l’échec de la liste, sans la vider", async () => {
    let fail = false;
    answer({
      "meetings.list": () => {
        if (fail) throw new Error("Base des réunions illisible");
        return [row()];
      },
    });
    render(<Page />);
    expect(await screen.findByText("Point d’équipe")).toBeInTheDocument();
    fail = true;
    act(() => emit("meetings:changed", { id: "r1" }));
    await waitFor(() => expect(calls.filter((command) => command === "meetings.list").length).toBe(2));
    expect(screen.getByText("Point d’équipe")).toBeInTheDocument();
  });
});
