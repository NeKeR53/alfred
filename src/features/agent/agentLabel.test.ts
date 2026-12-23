/** Le nom de l’agent, puis ce qu’il fait : jamais un titre de conversation (AP-121). */
import { beforeEach, describe, expect, it } from "vitest";
import { ALFRED_LOCALES, alfredMessages } from "../../i18n";
import { conversationLabel, isAgentConversation, labelOf, noteDeclared, taskAction } from "./agentLabel";
import type { Conversation, Turn } from "./model";

const agents = [
  { id: "alfred", name: "Alfred" },
  { id: "courrier", name: "Courrier" },
];

const turn = (id: string, startedAt: number, action?: string): Turn => ({
  id,
  user: { text: "Peux-tu relever mes mails du matin ?", attachments: [], contexts: [], ...(action ? { action } : {}) },
  items: [],
  status: "running",
  startedAt,
});

let next = 0;
const conversation = (extra: Partial<Conversation> = {}) =>
  ({
    id: `c${++next}`,
    title: "Peux-tu relever mes mails du matin ?",
    provider: "claude",
    turns: [],
    ...extra,
  }) as unknown as Conversation;

const label = (item: Conversation, headers: Conversation[] = []) => labelOf(item, [item, ...headers], agents);

describe("nom d’un agent et de son action", () => {
  let thread: Conversation;
  beforeEach(() => {
    thread = conversation({ thread: true, agent: "courrier" });
  });

  it("un fil sans action connue : le nom seul, ni son titre ni le premier message", () => {
    expect(label(thread)).toBe("Courrier");
    expect(label({ ...thread, turns: [turn("t1", 1)] })).toBe("Courrier");
    expect(label(conversation({ thread: true }))).toBe("Alfred");
    expect(conversationLabel(thread, agents)).toBe("Courrier");
  });

  it("la même chose avec chaque harnais", () => {
    for (const provider of ["claude", "codex", "opencode"] as const)
      expect(label({ ...thread, provider, turns: [turn("mission-1", 1, "Relève tes mails")] })).toBe(
        "Courrier · Relève tes mails",
      );
  });

  it("une mission menée dans le fil donne son titre ; la demande suivante l’oublie", () => {
    const mission = turn("mission-1", 1, "Relève tes mails");
    expect(label({ ...thread, turns: [mission] })).toBe("Courrier · Relève tes mails");
    // La fin d’un sous-agent prolonge la demande.
    expect(label({ ...thread, turns: [mission, turn("worker-1", 2)] })).toBe("Courrier · Relève tes mails");
    expect(label({ ...thread, turns: [mission, turn("t2", 3)] })).toBe("Courrier");
  });

  it("l’activité que l’agent déclare vaut pour la demande en cours seulement", () => {
    noteDeclared(thread.id, "Je lis vos mails", 10);
    expect(label({ ...thread, turns: [turn("t1", 5)] })).toBe("Courrier · Je lis vos mails");
    expect(label({ ...thread, turns: [turn("t1", 5), turn("t2", 20)] })).toBe("Courrier");
  });

  it("un délégué dit sa tâche, sans le numéro que le cœur donne à une mission sans titre", () => {
    const parent = conversation({ thread: true });
    const task = conversation({ parent: parent.id, agent: "courrier", taskKey: "Trier les factures" });
    expect(label(task, [parent])).toBe("Courrier · Trier les factures");
    expect(conversationLabel(task, agents)).toBe("Trier les factures");
    expect(label({ ...task, taskKey: "Courrier · a3f1" }, [parent])).toBe("Courrier");
    expect(taskAction("Courrier · a3f1", "Courrier")).toBeUndefined();
    expect(taskAction("Courrier · relance", "Courrier")).toBe("Courrier · relance");
  });

  it("un worker sans fiche n’a que son action, jamais le nom de qui l’a lancé", () => {
    const parent = conversation({ thread: true, agent: "courrier" });
    const worker = conversation({ parent: parent.id, taskKey: "Lire le lot 2" });
    expect(label(worker, [parent])).toBe("Lire le lot 2");
    expect(label({ ...worker, taskKey: undefined }, [parent])).toBe("Délégué");
  });

  it("un passage d’automatisation donne le nom de l’automatisation, quelle que soit la langue où il est né", () => {
    for (const { id: locale } of ALFRED_LOCALES) {
      const run = conversation({
        agent: "courrier",
        title: "Tri du matin · automatisation (3)",
        origin: {
          title: alfredMessages(locale).automations.conversationOrigin("Tri du matin"),
          reference: "automation:tri",
        },
      });
      expect(label(run)).toBe("Courrier · Tri du matin");
      expect(conversationLabel(run, agents)).toBe("Tri du matin · automatisation");
    }
  });

  it("une conversation ordinaire garde son titre", () => {
    const page = conversation({ title: "Un agent · délégué" });
    expect(isAgentConversation(page)).toBe(false);
    expect(label(page)).toBe("Un agent · délégué");
    expect(conversationLabel(page, agents)).toBe("Un agent · délégué");
  });

  it("un agent dont la fiche n’est pas encore lue : son identifiant, pas un titre", () => {
    expect(labelOf(thread, [thread], [])).toBe("courrier");
  });

  it("une archive du fil porte son mois ; la suite d’un mois chargé, son numéro (AP-122)", () => {
    const archive = (part: number) =>
      conversation({ agent: "courrier", archive: { of: "fil", month: "2026-11", part } } as Partial<Conversation>);
    expect(conversationLabel(archive(1), agents)).toBe("novembre 2026");
    expect(conversationLabel(archive(2), agents)).toBe("novembre 2026 (2)");
  });
});
