import { describe, expect, it } from "vitest";
import { aboutTurn, lastAssistantText, splitSubject, subjectOf, type Turn } from "./model";

const turn = (id: string, ...replies: string[]): Turn => ({
  id,
  status: "done",
  startedAt: 1,
  user: { text: "Vérifie les scripts de Gmail", attachments: [], contexts: [] },
  items: replies.map((content, index) => ({ kind: "message", id: `m${index}`, content })),
});

describe("le sujet d’une réponse (AP-143)", () => {
  it("est lu et retiré", () => {
    const read = splitSubject("<!-- sujet : Icônes des agents | autre -->\n\nTrois images sont prêtes.");
    expect(read).toEqual({ text: "Trois images sont prêtes.", subject: "Icônes des agents" });
    expect(lastAssistantText(turn("t", "<!--sujet: Panier-->C’est fait."))).toBe("C’est fait.");
    expect(splitSubject("Rien à retirer <!-- ici -->.").text).toBe("Rien à retirer <!-- ici -->.");
  });

  it("ne paraît pas pendant que la réponse s’écrit, ni mal formé", () => {
    for (const partial of ["<", "<!-- su", "<!-- sujet : Icô"]) expect(splitSubject(partial).text).toBe("");
    expect(splitSubject("<!-- sujet : Icônes\nLa réponse.")).toEqual({ text: "La réponse." });
    expect(splitSubject("<!-- sujet : -->\nOui.")).toEqual({ text: "Oui." });
    const code = "```html\n<!-- sujet : exemple -->\n```";
    expect(splitSubject(code).text).toBe(code);
  });

  it("vient du dernier message, et un message qui n’a que lui ne compte pas comme réponse", () => {
    const done = turn("t", "La réponse.", "<!-- sujet : Panier -->");
    expect([subjectOf(done), lastAssistantText(done)]).toEqual(["Panier", "La réponse."]);
  });

  it("dit au cœur la mission, ou la demande que l’utilisateur a écrite", () => {
    expect(aboutTurn(turn("task:a1:123", "Fini."))).toEqual({ mission: "a1" });
    expect(aboutTurn(turn("pill-9", "Fini."))).toEqual({ asked: "Vérifie les scripts de Gmail" });
    expect(aboutTurn(turn("automation-9", "Fini."))).toEqual({});
  });
});
