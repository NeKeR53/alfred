import { describe, expect, it } from "vitest";
import type { Conversation } from "./model";
import { finishedLength, finishedPart, sameDisplay } from "./streamText";

const shownOf = (text: string, sentences = false) => text.slice(0, finishedLength(text, sentences));

const writing = (text: string, change: object = {}) =>
  ({
    id: "c",
    updatedAt: 1,
    turns: [
      {
        id: "t",
        status: "running",
        items: [{ kind: "message", id: "m", content: text }],
        ...change,
      },
    ],
  }) as unknown as Conversation;
const textOf = (conversation: Conversation) => (conversation.turns[0].items[0] as { content: string }).content;

describe("morceaux finis d’une réponse", () => {
  it.each([
    ["un paragraphe attend sa ligne vide", "Un.\n\nDeux, en cours", "Un.\n\n"],
    ["un élément de liste finit au suivant", "- un\n- deux\n- tr", "- un\n- deux\n"],
    ["un titre attend la suite qu’il annonce", "Un.\n\n## Titre\n\nDéb", "Un.\n\n"],
    ["un titre finit le paragraphe d’avant", "Un.\n## Titre\n", "Un.\n"],
    ["du code se montre ligne par ligne", "```js\nconst a = 1;\n\ncons", "```js\nconst a = 1;\n\n"],
    ["une clôture plus courte ne ferme pas le code", "````md\n```\na\n- b", "````md\n```\na\n"],
    ["un tableau se montre après sa ligne de tirets", "| A | B |\n|---|---|\n| 1 |", "| A | B |\n|---|---|\n"],
    ["un en-tête de tableau seul attend", "| A | B |\n|--", ""],
    ["rien de fini", "Bonjour, je", ""],
  ])("%s", (_, text, shown) => expect(shownOf(text)).toBe(shown));

  it("un long paragraphe se montre phrase par phrase, jamais dans du code ou un tableau", () => {
    expect(shownOf("Un.\n\nDeux. Trois ! Quatre, en", true)).toBe("Un.\n\nDeux. Trois !");
    expect(shownOf("Version 1.2 en", true)).toBe("");
    expect(shownOf("```\nx\na. b. c", true)).toBe("```\nx\n");
  });
});

describe("texte montré pendant l’écriture", () => {
  it("montre le premier morceau mot à mot, puis des morceaux finis", () => {
    const first = writing("Bonjour, je");
    expect(finishedPart(first, undefined, 0, 0)).toBe(first);
    expect(textOf(finishedPart(writing("Un.\n\nDeux, en"), first, 0, 0))).toBe("Un.\n\n");
  });

  it("ne raccourcit jamais ce qui est affiché, sauf si le harnais réécrit son message", () => {
    const shown = writing("Un.\n\nDeux");
    expect(textOf(finishedPart(writing("Un.\n\nDeux, en"), shown, 0, 0))).toBe("Un.\n\nDeux");
    expect(textOf(finishedPart(writing("Autre.\n\nDeux, en"), shown, 0, 0))).toBe("Autre.\n\n");
  });

  it("montre tout quand le harnais se tait, quand le tour finit ou quand autre chose suit le message", () => {
    const quiet = writing("Un.\n\nDeux, en");
    expect(finishedPart(quiet, undefined, 0, 800)).toBe(quiet);
    const done = writing("Un.\n\nDeux, en", { status: "done" });
    expect(finishedPart(done, undefined, 0, 0)).toBe(done);
    const followed = writing("", {
      items: [
        { kind: "message", id: "m", content: "Un.\n\nDeux, en" },
        { kind: "activity", id: "a" },
      ],
    });
    expect(finishedPart(followed, undefined, 0, 0)).toBe(followed);
  });

  it("ne redessine que si l’affichage change", () => {
    const shown = writing("Un.");
    expect(sameDisplay(shown, writing("Un."))).toBe(true);
    expect(sameDisplay(shown, writing("Un. Deux."))).toBe(false);
    expect(sameDisplay(shown, writing("Un.", { error: "x" }))).toBe(false);
    expect(sameDisplay(undefined, writing("Un."))).toBe(false);
  });
});
