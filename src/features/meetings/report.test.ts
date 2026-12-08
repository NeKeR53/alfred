import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke } from "../../lib/native";
import { splitLines, writeSummary } from "./report";

const summary = (text: string) => ({ summary: text, decisions: [], actions: [] });

let saved: unknown;
function transcript(text: string) {
  vi.mocked(invoke).mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "meetings.transcript") return { text, title: "Point" } as never;
    if (command === "meetings.summary.set") {
      saved = args.summary;
      return { id: args.id, summary: args.summary } as never;
    }
    throw new Error(command);
  });
}

beforeEach(() => {
  saved = undefined;
});

it("découpe entre deux lignes, sans dépasser la taille", () => {
  expect(splitLines("aaa\nbbb\nccc", 7)).toEqual(["aaa\nbbb", "ccc"]);
  expect(splitLines("un", 7)).toEqual(["un"]);
});

it("une courte transcription se résume en un appel, et le compte rendu s’enregistre", async () => {
  transcript("[00:01] Claire : bonjour");
  const ask = vi.fn(async () => summary("court"));
  await writeSummary("r1", ask);
  expect(ask).toHaveBeenCalledTimes(1);
  expect(saved).toEqual(summary("court"));
});

it("une longue transcription se résume par parties, puis les parties se fondent", async () => {
  const line = `[00:01] Claire : ${"x".repeat(1000)}`;
  transcript(Array.from({ length: 200 }, () => line).join("\n"));
  const ask = vi.fn(async (request: { context: unknown }) =>
    summary((request.context as { parties?: unknown[] }).parties ? "fusion" : "partie"),
  );
  await writeSummary("r1", ask as never);
  // 200 000 signes : trois parties de 90 000 au plus, puis la fusion.
  expect(ask).toHaveBeenCalledTimes(4);
  expect(saved).toEqual(summary("fusion"));
});

it("refuse une réunion sans transcription", async () => {
  transcript("  ");
  await expect(writeSummary("r1", vi.fn())).rejects.toThrow("pas encore de transcription");
});
