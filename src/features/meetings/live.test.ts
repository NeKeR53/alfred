/**
 * La réunion suivie en direct : une seule lecture au départ, puis des ajouts. Vérifié avec un cœur qui ne répond jamais,
 * une lecture en panne, des événements perdus et une réunion de deux heures.
 */
import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  const handlers = new Map<string, Array<(payload: unknown) => void>>();
  return {
    handlers,
    emit(name: string, payload: unknown) {
      for (const handler of [...(handlers.get(name) ?? [])]) handler(payload);
    },
  };
});

vi.mock("../../lib/native", () => ({
  inTauri: false,
  invoke: vi.fn(),
  onNativeEvent: (name: string, handler: (payload: unknown) => void) => {
    native.handlers.set(name, [...(native.handlers.get(name) ?? []), handler]);
    return () =>
      native.handlers.set(
        name,
        (native.handlers.get(name) ?? []).filter((one) => one !== handler),
      );
  },
}));

import { invoke } from "../../lib/native";
import { followMeeting, meetingStore } from "./live";
import { meterOf } from "./meter";

const segment = (idx: number, startMs: number, text: string, speaker: number | null = null) => ({
  idx,
  startMs,
  endMs: startMs + 2_000,
  text,
  speaker,
});
let meeting: Record<string, unknown> & { segments: ReturnType<typeof segment>[] };
let calls: string[];
let answer: (command: string) => Promise<unknown>;

beforeEach(() => {
  native.handlers.clear();
  calls = [];
  meeting = {
    title: "Point projet",
    status: "recording",
    segments: [segment(0, 0, "Bonjour à tous."), segment(1, 3_000, "On commence.")],
    speakers: [],
    summary: null,
  };
  answer = async (command) =>
    command === "meetings.get"
      ? structuredClone(meeting)
      : {
          status: meeting.status,
          speakers: meeting.speakers,
          passages: meeting.segments.map((one) => [one.idx, one.startMs, one.speaker]),
        };
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === "meetings.voices.list") return Promise.resolve([{ name: "Paul" }]) as Promise<never>;
    calls.push(command);
    return answer(command) as Promise<never>;
  });
});

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

it("ajoute chaque phrase sans rien relire, et ne relit que les noms à chaque passe", async () => {
  const stop = followMeeting("m1");
  const store = meetingStore("m1");
  await settle();
  expect(store.getState().passages.map((one) => one.text)).toEqual(["Bonjour à tous.", "On commence."]);
  const [first] = store.getState().passages;

  native.emit("meetings:segment", { id: "m1", segment: segment(2, 6_000, "Le budget est validé.") });
  native.emit("meetings:segment", { id: "autre", segment: segment(3, 9_000, "Une autre réunion.") });
  expect(store.getState().passages).toHaveLength(3);
  expect(store.getState().passages[0]).toBe(first);
  expect(calls).toEqual(["meetings.get"]);

  // Une passe nomme la voix de la deuxième phrase seulement.
  meeting.segments = [meeting.segments[0], segment(1, 3_000, "On commence.", 0), segment(2, 6_000, "", null)];
  meeting.speakers = [{ speaker: 0, name: "Paul", named: true }];
  native.emit("meetings:changed", { id: "m1", speakers: true });
  await settle();
  expect(calls).toEqual(["meetings.get", "meetings.speakers"]);
  const { passages, speakers } = store.getState();
  expect(passages.map((one) => one.speaker)).toEqual([null, "0", null]);
  expect(passages[0]).toBe(first);
  expect(passages[2]?.text).toBe("Le budget est validé.");
  expect(speakers).toEqual([{ id: "0", name: "Paul", isNamed: true }]);
  stop();
});

it("garde la phrase arrivée pendant la lecture, et une seule relecture après des événements perdus", async () => {
  let release: (value: unknown) => void = () => undefined;
  const early = structuredClone(meeting);
  answer = () => new Promise((resolve) => (release = resolve));
  const stop = followMeeting("m2");
  native.emit("meetings:segment", { id: "m2", segment: segment(2, 6_000, "Pendant la lecture.") });
  expect(
    meetingStore("m2")
      .getState()
      .passages.map((one) => one.text),
  ).toEqual(["Pendant la lecture."]);
  for (let index = 0; index < 5; index++) native.emit("events:lagged", null);
  release(early);
  await settle();
  expect(meetingStore("m2").getState().passages).toHaveLength(3);
  expect(calls).toHaveLength(2);
  stop();
});

it("reste utilisable quand le cœur ne répond jamais, et garde le texte quand une lecture échoue", async () => {
  answer = () => new Promise(() => undefined);
  const stop = followMeeting("m3");
  await settle();
  expect(meetingStore("m3").getState().isLoading).toBe(true);
  native.emit("meetings:segment", { id: "m3", segment: segment(0, 0, "Déjà lisible.") });
  expect(meetingStore("m3").getState().passages).toHaveLength(1);
  stop();

  answer = async () => structuredClone(meeting);
  const again = followMeeting("m4");
  await settle();
  answer = () => Promise.reject(new Error("base occupée"));
  native.emit("meetings:changed", { id: "m4" });
  await settle();
  const { error, passages } = meetingStore("m4").getState();
  expect(error).toContain("base occupée");
  expect(passages).toHaveLength(2);
  native.emit("meetings:changed", { id: "m4", deleted: true });
  expect(meetingStore("m4").getState().isGone).toBe(true);
  again();
});

it("relit les textes quand la séparation finale a coupé un passage, sans changer les identifiants des autres", async () => {
  const stop = followMeeting("m5");
  await settle();
  const before = meetingStore("m5").getState().passages;
  meeting.status = "ready";
  meeting.segments = [segment(0, 0, "Bonjour à tous."), segment(1, 1_000, "Salut."), segment(2, 3_000, "On commence.")];
  native.emit("meetings:changed", { id: "m5", speakers: true });
  await settle();
  const { passages } = meetingStore("m5").getState();
  expect(passages.map((one) => one.id)).toEqual(["0", "1000", "3000"]);
  expect(passages[2]).toBe(before[1]);
  stop();
});

it("deux vues partagent la même lecture, et l’extrait suivant n’est pas coupé par la fin du premier", async () => {
  const [one, two] = [followMeeting("m6"), followMeeting("m6")];
  await settle();
  expect(calls).toEqual(["meetings.get"]);
  native.emit("meetings:sample", { id: "m6", speaker: 0, playing: true, durationMs: 4_000 });
  native.emit("meetings:sample", { id: "m6", speaker: 1, playing: true });
  native.emit("meetings:sample", { id: "m6", speaker: 0, playing: false });
  expect(meetingStore("m6").getState().sample).toEqual({ speaker: "1", isPlaying: true });
  one();
  one();
  native.emit("meetings:segment", { id: "m6", segment: segment(2, 6_000, "Toujours suivi.") });
  expect(meetingStore("m6").getState().passages).toHaveLength(3);
  two();
  expect(native.handlers.get("meetings:segment")).toEqual([]);
});

it("deux heures de réunion : une phrase de plus s’ajoute sans toucher aux 2 500 autres", async () => {
  meeting.segments = Array.from({ length: 2_500 }, (_, index) => segment(index, index * 2_900, `Phrase ${index}`, 0));
  const stop = followMeeting("m7");
  await settle();
  const before = meetingStore("m7").getState().passages;
  const asked = performance.now();
  native.emit("meetings:segment", { id: "m7", segment: segment(2_500, 7_250_000, "La dernière.") });
  expect(performance.now() - asked).toBeLessThan(100);
  const after = meetingStore("m7").getState().passages;
  expect(after).toHaveLength(2_501);
  expect(before.every((passage, index) => passage === after[index])).toBe(true);
  stop();
});

it("la mesure du son garde 64 niveaux, le même objet, et cesse d’écouter sans lecteur", () => {
  const meter = meterOf("m8");
  let told = 0;
  const stop = meter.subscribe(() => told++);
  for (let index = 1; index <= 100; index++)
    native.emit("meetings:level", { id: "m8", mic: 0.05, system: 0.2, elapsedMs: index * 100 });
  native.emit("meetings:level", { id: "autre", mic: 1, elapsedMs: 5 });
  expect(told).toBe(100);
  expect(meter.read().levels).toHaveLength(64);
  expect(meter.read().elapsedMs).toBe(10_000);
  stop();
  expect(native.handlers.get("meetings:level")).toEqual([]);
  expect(meterOf("m8")).toBe(meter);
});
