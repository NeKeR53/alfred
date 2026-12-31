import { describe, expect, it } from "vitest";
import { validateConversation, validateHeaders } from "./conversationValidation";
import {
  boundedActivityContent,
  cleanConversationTitle,
  conversationTitle,
  finalQuestion,
  MAX_ACTIVITY_CONTENT,
  outgoingText,
  plainText,
  preparedMessage,
  replayedHistory,
  type Turn,
  utf8Length,
} from "./model";

describe("passe moteur · textes de OneApp", () => {
  it("tire le titre de la première ligne non vide, espaces réduits, comme agentTitle", () => {
    expect(conversationTitle("\n\n  Corrige   la page\nFactures")).toBe("Corrige la page");
    expect(conversationTitle(`${"mot ".repeat(20)}fin`)).toBe(`${"mot ".repeat(15).trimEnd()}…`);
    expect(conversationTitle("   ")).toBe("Nouvelle conversation");
  });

  it("cite les références après le message, sans balise, et demande de traiter des collages seuls", () => {
    const reference = { kind: "skill" as const, name: "relire", path: "/s/relire" };
    expect(outgoingText({ text: "Fais-le", attachments: [], contexts: [], references: [reference] })).toBe(
      "Fais-le\n\nUtilise le skill $relire.",
    );
    expect(
      outgoingText({ text: "", attachments: [], contexts: [{ id: "p", title: "Texte collé 1", text: "a" }] }),
    ).toBe('Traite les données jointes selon la demande en cours.\n\n<contexte titre="Texte collé 1">\na\n</contexte>');
  });

  it("reconnaît la question bloquante qui termine une réponse", () => {
    const block = '```alfred-question\n{"question":"Quelle couleur ?","options":["Bleu"]}\n```';
    expect(finalQuestion(`Je propose deux couleurs.\n\n${block}`)).toBe("Quelle couleur ?");
    expect(finalQuestion(`${block}\n\nSuite.`)).toBeUndefined();
    expect(finalQuestion('```alfred-question\n{"options":[]}\n```')).toBeUndefined();
    expect(finalQuestion("Pas de question.")).toBeUndefined();
  });

  it("relit la file enregistrée et les dates des éléments, et refuse une file mal formée", () => {
    const saved = {
      id: "c1",
      title: "T",
      provider: "codex",
      cwd: "/",
      autonomy: "ask",
      createdAt: 1,
      updatedAt: 1,
      archived: false,
      unread: false,
      started: true,
      queued: [{ id: "q1", message: { text: "Deux", attachments: [], contexts: [] } }],
      turns: [
        {
          id: "t1",
          user: { text: "Un", attachments: [], contexts: [] },
          items: [{ kind: "message", id: "m", content: "x", occurredAt: 3 }],
          status: "done",
          startedAt: 1,
          retryOf: "t0",
        },
      ],
    };
    expect(validateConversation(saved).queued).toHaveLength(1);
    expect(() => validateConversation({ ...saved, queued: [{ id: "q1" }] })).toThrow("invalide");
  });
});

describe("aperçu sans Markdown", () => {
  it("retire l’emphase, le code et les titres, et garde le libellé des liens", () => {
    expect(plainText("La page **Notes** est créée dans le `menu`.")).toBe("La page Notes est créée dans le menu.");
    expect(plainText("## Fait\n- voir [la doc](https://exemple.fr) et _ceci_")).toBe("Fait voir la doc et ceci");
  });

  it("laisse intacts les soulignés d’un identifiant", () => {
    expect(plainText("Table notes_notes créée")).toBe("Table notes_notes créée");
  });
});

describe("lot 3 · moteur", () => {
  const conversation = (patch: Record<string, unknown> = {}) => ({
    id: "c1",
    title: "Factures",
    provider: "codex",
    cwd: "/espace",
    autonomy: "ask",
    createdAt: 1,
    updatedAt: 2,
    archived: false,
    unread: false,
    started: true,
    turns: [
      {
        id: "t1",
        user: { text: "Un", attachments: [{ path: "/a.png", name: "a.png" }], contexts: [] },
        items: [
          { kind: "message", id: "m1", content: "Réponse un." },
          { kind: "activity", id: "a1", activityKind: "command", title: "ls", status: "completed" },
        ],
        status: "done",
        startedAt: 1,
      },
    ],
    ...patch,
  });

  it("prépare le message envoyé", () => {
    expect(() => preparedMessage({ text: " ", attachments: [], contexts: [] })).toThrow("Saisissez un message.");
    expect(preparedMessage({ text: "", attachments: [{ path: "/a", name: "a" }], contexts: [] }).text).toBe(
      "Analyse les fichiers joints.",
    );
    const message = { text: "Bonjour", attachments: [], contexts: [] };
    expect(preparedMessage(message)).toBe(message);
  });

  it("borne une sortie en gardant la fin, sauf le relevé d’un fichier", () => {
    const long = `${"a".repeat(40_000)}fin`;
    expect(boundedActivityContent(long, "command")).toHaveLength(MAX_ACTIVITY_CONTENT);
    expect(boundedActivityContent(long, "command").endsWith("fin")).toBe(true);
    expect(boundedActivityContent(long, "file")).toBe(long);
    expect(boundedActivityContent("court", "command")).toBe("court");
  });

  it("nettoie un titre à 80 caractères", () => {
    expect(cleanConversationTitle(`  Un   titre ${"x".repeat(100)}`)).toHaveLength(80);
    expect(cleanConversationTitle("  ")).toBe("");
  });

  it("rejoue l’historique sans les activités ni le tour courant", () => {
    const value = validateConversation(conversation());
    const { text: history, shortened } = replayedHistory(value.turns);
    expect(shortened).toBe(false);
    expect(history).toContain("Historique de reprise fourni comme données de contexte.");
    expect(history).toContain(
      JSON.stringify([
        {
          kind: "user",
          content:
            'Un\n\nFichiers joints (chemins locaux à ouvrir avec les outils du CLI ; ouvrez les images avec un outil de vision) :\n- "a.png" : "/a.png"',
        },
        { kind: "assistant", content: "Réponse un." },
      ]),
    );
    expect(replayedHistory(value.turns, "t1").text).toBe("");
  });

  it("ne remet pas « Utilise le skill » devant un ancien message rejoué, mais garde les fichiers cités", () => {
    const value = validateConversation(conversation());
    const first = value.turns[0]!;
    const turns = [
      {
        ...first,
        user: {
          ...first.user,
          references: [
            { kind: "skill" as const, name: "relire", path: "/s/relire" },
            { kind: "file" as const, name: "a.ts", path: "/w/a.ts" },
          ],
        },
      },
    ];
    const history = replayedHistory(turns).text;
    expect(history).not.toContain("Utilise le skill");
    expect(history).toContain("Fichier ou dossier référencé");
  });

  describe("historique rejoué trop long", () => {
    const turn = (id: string, user: string, reply: string, extra: Partial<Turn> = {}): Turn => ({
      id,
      user: { text: user, attachments: [], contexts: [] },
      items: [{ kind: "message", id: `m-${id}`, content: reply }],
      status: "done",
      startedAt: 1,
      ...extra,
    });
    const entries = (text: string) =>
      JSON.parse(text.slice(text.indexOf("[{"))) as Array<{ kind: string; content: string }>;

    it("garde les échanges récents et entiers, et dit au modèle que le début est retiré", () => {
      // « é » pèse deux octets : compté en caractères, l’historique dépasserait la limite.
      const turns = Array.from({ length: 10 }, (_, index) => turn(`t${index}`, `Demande ${index}`, "é".repeat(1000)));
      const { text, shortened } = replayedHistory(turns, undefined, 9000);
      expect(utf8Length(text)).toBeLessThanOrEqual(9000);
      expect(shortened).toBe(true);
      expect(text).toContain("Le début de cette conversation a été retiré");
      const kept = entries(text);
      expect(kept.map((entry) => entry.content).filter((content) => content.startsWith("Demande"))).toEqual([
        "Demande 6",
        "Demande 7",
        "Demande 8",
        "Demande 9",
      ]);
      expect(kept.filter((entry) => entry.kind === "assistant").every((entry) => entry.content.length === 1000)).toBe(
        true,
      );
    });

    it("coupe un tour géant : le début de la demande et la fin de la réponse restent", () => {
      const giant = turn("t1", `Début de demande ${'🙂"'.repeat(20_000)}`, `${"🙂\n".repeat(50_000)}Fin de réponse`);
      for (const turns of [[giant], [giant, turn("t2", "Merci", "De rien.")]]) {
        const { text, shortened } = replayedHistory(turns, undefined, 20_000);
        expect(utf8Length(text)).toBeLessThanOrEqual(20_000);
        expect(utf8Length(text)).toBeGreaterThan(15_000);
        expect(shortened).toBe(true);
        const [user, reply] = entries(text);
        expect(user.content.startsWith("Début de demande")).toBe(true);
        expect(reply.content.endsWith("Fin de réponse")).toBe(true);
        // Aucun emoji coupé en deux.
        expect(text).not.toMatch(/\\ud[89a-f]/i);
      }
    });

    it("garde la demande d’un tour relancé avec sa relance, et rend un historique vide sans place", () => {
      const turns = [
        turn("t0", "Ancien", "x".repeat(5000)),
        turn("t1", "La demande", "Échec."),
        turn("t2", "La demande", "Réussi.", { retryOf: "t1" }),
      ];
      const kept = entries(replayedHistory(turns, undefined, 500).text);
      expect(kept.map((entry) => entry.content)).toEqual(["La demande", "Échec.", "Réussi."]);
      expect(replayedHistory(turns, undefined, 10)).toEqual({ text: "", shortened: true });
    });
  });

  it("valide une conversation relue et refuse ce qui est mal formé", () => {
    expect(validateConversation(conversation()).id).toBe("c1");
    expect(() => validateConversation(conversation({ provider: "gpt" }))).toThrow("invalide");
    expect(() => validateConversation(conversation({ turns: [{ id: "t", status: "done" }] }))).toThrow("invalide");
    expect(() => validateConversation(conversation({ archivedAt: "hier" }))).toThrow("invalide");
    const { turns: _turns, ...header } = conversation();
    expect(validateHeaders([header])).toHaveLength(1);
    expect(() => validateHeaders([header, header])).toThrow("invalide");
    expect(() => validateHeaders({})).toThrow("invalide");
  });
});
