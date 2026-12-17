import { describe, expect, it } from "vitest";
import { completeSentences } from "../liveReading";
import { plainText } from "../model";
import { linkAgentFiles } from "./agentFileLinks";
import { isViewLink, parseViewTarget, viewFromLink } from "./viewLinks";

const read = (markdown: string) => {
  const href = /\]\((#vue:[^)\s]+)\)/.exec(linkAgentFiles(markdown, { views: true }))?.[1];
  return href ? viewFromLink(href) : undefined;
};
const bilan = `[Bilan T4](<vue:presentations/apercu#bilan-t4 {"fichier": "f_1", "note": "a) b. c"}>)`;
const link = { view: "presentations/apercu", key: "bilan-t4", data: { fichier: "f_1", note: "a) b. c" } };

describe("lien de vue", () => {
  it("garde la vue, la clé, les données et le titre, avec ou sans chevrons", () => {
    expect(read(`Voici ${bilan}.`)).toEqual({ title: "Bilan T4", link });
    expect(read(bilan.replace("<", "").replace(">", ""))).toEqual({ title: "Bilan T4", link });
    expect(read("[**Devis \\[12\\]**](vue:devis/fiche)")).toEqual({
      title: "Devis [12]",
      link: { view: "devis/fiche" },
    });
  });

  it("relie chaque ligne d’une liste et d’un tableau, à côté des liens de fichier", () => {
    const list = linkAgentFiles(
      `- ${bilan}\n- [Deck](<vue:presentations/apercu {"fichier":"f|2"}>)\n| ${bilan} | notes.md |`,
      {
        views: true,
      },
    );
    expect(list.match(/#vue:/g)).toHaveLength(3);
    expect(list).not.toContain("f|2");
    expect(list).toContain("[notes.md](#fichier:notes.md)");
  });

  it("laisse le code tel quel, et se réduit à son libellé là où rien ne peut l’ouvrir", () => {
    expect(linkAgentFiles(`\`${bilan}\``, { views: true })).toBe(`\`${bilan}\``);
    expect(linkAgentFiles(`\`\`\`\n${bilan}\n\`\`\``, { views: true })).toBe(`\`\`\`\n${bilan}\n\`\`\``);
    expect(linkAgentFiles(bilan)).toBe("Bilan T4");
  });

  it("lit une cible encodée, une clé échappée, et refuse une cible mal écrite", () => {
    expect(parseViewTarget("vue:a/b%20%7B%22id%22%3A1%7D")).toEqual({ view: "a/b", data: { id: 1 } });
    expect(parseViewTarget('vue:a/b#cent%25 %7Bx} {"t":"\\u003cb\\u003e"}')).toEqual({
      view: "a/b",
      key: "cent% {x}",
      data: { t: "<b>" },
    });
    expect(parseViewTarget("vue:a/b#jira:PORTAIL-40")).toEqual({ view: "a/b", key: "jira:PORTAIL-40" });
    expect(() => parseViewTarget('vue:a/b {"id":}')).toThrow();
    expect(() => parseViewTarget("vue:rien")).toThrow("illisible");
    expect(() => read('[X](<vue:a/b {"id":}>)')).toThrow();
    expect(isViewLink("https://exemple.fr")).toBe(false);
  });

  it("ne montre pas la cible pendant l’écriture du message", () => {
    expect(linkAgentFiles(`Voici ${bilan.slice(0, 45)}`, { views: true })).toBe("Voici Bilan T4");
  });

  it("se lit et se résume par son libellé seul, sans couper la phrase dans ses données", () => {
    expect(plainText(`Voici ${bilan}, prêt.`)).toBe("Voici Bilan T4, prêt.");
    const text = `C’est fait. Voici ${bilan}`;
    for (let end = "C’est fait. ".length; end <= text.length; end += 1)
      expect(completeSentences(text.slice(0, end))).toBe("C’est fait.");
    const titled = 'Fini. [Bilan : synthèse](<vue:a/b {"id": 1}>) est prêt. ';
    expect(completeSentences(titled.slice(0, 20))).toBe("Fini.");
    expect(completeSentences(titled)).toBe(titled.trimEnd());
  });
});
