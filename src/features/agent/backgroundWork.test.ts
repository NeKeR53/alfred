import { describe, expect, it } from "vitest";
import { backgroundNews, backgroundWorkOf, splitContract, workOutcome } from "./backgroundWork";
import type { ConversationHeader } from "./model";

const header = (id: string, extra: Partial<ConversationHeader>): ConversationHeader =>
  ({
    id,
    title: id,
    provider: "claude",
    cwd: "/e",
    createdAt: 1,
    updatedAt: 1,
    started: true,
    lastStatus: "done",
    ...extra,
  }) as ConversationHeader;
const automation = { reference: "automation:nouveau", title: "Nouveau mail" };
const block = (json: string) => `\`\`\`json\n${json}\n\`\`\``;

describe("travaux de fond dans le fil de l’agent (AP-48)", () => {
  const headers = [
    header("fil", { agent: "mails", thread: true }),
    header("sous", { parent: "fil", createdAt: 3 }),
    header("passage", { agent: "mails", origin: automation, createdAt: 2, archived: true }),
    header("worker", { parent: "alfred-fil" }),
    header("page", { agent: "mails", origin: { reference: "notes/liste", title: "Notes" } }),
  ];

  it("montre passages et sous-agents de l’agent, archivés compris, dans l’ordre ; le reste va à Alfred", () => {
    expect(backgroundWorkOf(headers, "mails").map(({ id }) => id)).toEqual(["passage", "sous"]);
    expect(backgroundWorkOf(headers, "alfred").map(({ id }) => id)).toEqual(["worker"]);
  });

  it("retire le contrat de retour du texte, sans toucher à un autre bloc JSON", () => {
    const contract = block('{ "status": "partial", "summary": "Six mails lus" }');
    expect(splitContract(`Voici.\n${contract}`)).toMatchObject({ text: "Voici." });
    expect(splitContract(contract).text).toBe("Six mails lus");
    const sample = `Voici.\n${block('{ "a": 1 }')}`;
    expect(splitContract(sample)).toEqual({ text: sample });
  });

  it("dit une panne et un arrêt, jamais un succès par défaut", () => {
    expect(workOutcome(header("a", { lastStatus: "error" }))).toBe("failed");
    expect(workOutcome(header("a", { lastStatus: "cancelled" }))).toBe("stopped");
    expect(workOutcome(header("a", { pendingQuestion: "Lequel ?" }))).toBe("partial");
    expect(workOutcome(header("a", {}))).toBe("success");
  });

  it("donne à l’agent ses passages finis depuis son dernier message", () => {
    const work = header("passage", { agent: "mails", origin: automation, updatedAt: 5, preview: "Paul demande." });
    expect(backgroundNews([work], "mails", 4)).toBe("- passage : fait. Paul demande.");
    expect(backgroundNews([work], "mails", 5)).toBe("");
  });
});
