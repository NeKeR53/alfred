/** AP-155, AP-156 : pour chaque genre de carte, une seule façon d’ouvrir, et chaque bouton dit ce qu’il fait. */
import { describe, expect, it } from "vitest";
import { messages } from "../../i18n";
import type { PillNotice, PillQuestion } from "./api";
import { cardOf, type Drawn } from "./cards";
import { askOf, contentsOf } from "./reading/ask";

const drawn = (): Drawn => ({
  team: { agents: [], own: [] } as unknown as Drawn["team"],
  labels: messages().pill,
  isMac: true,
  pictures: {},
  suite: { checked: {}, report: {}, mailed: {} },
});

const question = (more: Partial<PillQuestion>): PillQuestion => ({
  id: "q1",
  agent: "Alfred",
  conversation: "c1",
  question: "Je continue ?",
  items: [],
  choices: [],
  actions: [],
  askedAt: 1,
  ...more,
});
const asked = (more: Partial<PillQuestion>): PillNotice => ({ card: "question", question: question(more) });
const news = (more: Partial<Extract<PillNotice, { card: "news" }>>): PillNotice => ({
  card: "news",
  id: "news:1",
  at: 1,
  conversation: "c1",
  text: "Le détail.",
  ...more,
});
const show = { label: "Re : devis", body: "Bonjour Claire", action: { label: "Envoyer" } };
const approval = {
  id: "a1",
  detail: "rm -r build",
  options: [
    { id: "yes", kind: "allow" as const },
    { id: "always", kind: "allowAlways" as const },
    { id: "no", kind: "deny" as const },
  ],
};

const KINDS: [string, PillNotice, boolean | undefined][] = [
  // Ce que le centre a de plus n’est qu’un texte plié : socle-ui le voit à la mesure.
  ["question", asked({ choices: [{ id: "1", label: "Oui" }] }), undefined],
  ["proposition", asked({ items: [{ id: "1", title: "Réponse", show }] }), true],
  ["accord", asked({ approval }), undefined],
  ["mail", news({ content: "content:1", text: "Bonjour,\nvoici le devis." }), true],
  ["fichiers", news({ lines: [{ id: "0", title: "a.pdf", file: { path: "/d/a.pdf", kind: "pdf" } }] }), true],
  ["compte rendu", news({ content: "content:2", title: "Compte rendu" }), true],
  ["panne", news({ failed: true, text: "Le service ne répond pas." }), undefined],
];

describe("les cartes de la pastille", () => {
  it.each(KINDS)("%s : une seule façon d’ouvrir, une info-bulle sur chaque geste", (_, notice, canOpen) => {
    const card = cardOf(notice, drawn());
    expect(card.canOpen).toBe(canOpen);
    const gestures = [
      ...(card.answers ?? []),
      ...(card.tools ?? []),
      ...(card.files ?? []).flatMap((f) => f.tools ?? []),
    ];
    // Aucun bouton ne fait qu’ouvrir au centre : l’icône de la carte le fait.
    expect(gestures.filter(({ id }) => id === "__see" || id === "see")).toEqual([]);
    for (const gesture of gestures) expect((gesture as { hint?: string }).hint, gesture.label).toBeTruthy();
    expect(card).not.toHaveProperty("preview");
  });

  it("un accord ouvert au centre a ses deux boutons, et montre ce qu’il autorise", () => {
    const waiting = question({ approval, question: "Lancer cette commande ?" });
    const ask = askOf(waiting);
    expect(ask?.answers.map(({ label, hint }) => [label, Boolean(hint)])).toEqual([
      [messages().pill.approval.allow, true],
      [messages().pill.approval.deny, true],
    ]);
    const [content] = contentsOf(waiting);
    expect(content?.show.body).toContain("rm -r build");
    // La question est le titre de la fenêtre : le contenu ne la redit pas.
    expect(content?.show.body).not.toContain("Lancer cette commande ?");
  });

  it("une image à juger ne se montre pas sur la carte : une ligne dit ce qu’il y a à voir", () => {
    const items = ["a", "b"].map((id) => ({ id, title: id, show: { label: id, body: "", image: `/${id}.png` } }));
    const card = cardOf(asked({ items }), drawn());
    expect(card.toSee).toBe("2 images");
    expect(card.images).toBeUndefined();
    // Des lignes qui ne sont pas des réponses ne se cliquent pas.
    expect(card.hasItemChoice).toBeUndefined();
  });
});
