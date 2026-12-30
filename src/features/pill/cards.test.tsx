/** AP-155, AP-156 : pour chaque genre de carte, une seule façon d’ouvrir, et chaque bouton dit ce qu’il fait. */
import { describe, expect, it } from "vitest";
import { messages } from "../../i18n";
import { cardOf, type Drawn } from "./cards";
import type { PillNotice, PillQuestion } from "./core";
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
  // `false` : la carte ne plie rien à elle, son contenu a son lien (AP-163). Ce que le centre a de plus n’est qu’un texte plié : socle-ui le voit à la mesure.
  ["question", asked({ choices: [{ id: "1", label: "Oui" }] }), undefined],
  ["proposition", asked({ items: [{ id: "1", title: "Réponse", show }] }), false],
  ["accord", asked({ approval }), undefined],
  ["mail", news({ content: "content:1", text: "Bonjour,\nvoici le devis." }), true],
  ["fichiers", news({ lines: [{ id: "0", title: "a.pdf", file: { path: "/d/a.pdf", kind: "pdf" } }] }), false],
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
    // Aucun bouton ne fait qu’ouvrir au centre : un lien ou l’icône de la carte le fait.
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

  it("au centre, les lignes à choisir sont les réponses de la carte, dans le même ordre, et ne s’écrivent qu’une fois", () => {
    const waiting = question({
      items: [
        { id: "1", title: "Publier", detail: "Tous les magasins" },
        { id: "2", title: "Garder", status: { label: "Urgent", tone: "danger" } },
      ],
      actions: [{ id: "later", label: "Plus tard" }],
    });
    const ask = askOf(waiting);
    expect(ask?.answers.map(({ id, label, detail }) => [id, label, detail])).toEqual([
      ["1", "Publier", "Tous les magasins"],
      ["2", "Garder", "Urgent"],
      ["later", "Plus tard", undefined],
    ]);
    const card = cardOf({ card: "question", question: waiting }, drawn());
    expect(card.items?.map(({ title }) => title)).toEqual(["Publier", "Garder"]);
    expect(card.hasItemChoice).toBe(true);
    const [content] = contentsOf(waiting);
    expect(content?.show.body).not.toContain("Publier");
  });

  it("des choix sans détail sont des boutons, même quatre : socle-ui les liste s’ils ne tiennent pas", () => {
    const choices = ["Oui", "Non", "Plus tard", "Jamais"].map((label) => ({ id: label, label }));
    const card = cardOf(asked({ choices }), drawn());
    expect(card.items).toEqual([]);
    expect(card.answers?.map(({ label }) => label).slice(0, 4)).toEqual(["Oui", "Non", "Plus tard", "Jamais"]);
    const explained = choices.map((choice) => ({ ...choice, description: "Pourquoi" }));
    expect(cardOf(asked({ choices: explained }), drawn()).hasItemChoice).toBe(true);
    expect(askOf(question({ choices: explained }))?.answers.map(({ detail }) => detail)).toEqual(
      Array(4).fill("Pourquoi"),
    );
  });

  // AP-163 : un contenu s’ouvre par un lien dans le texte ; l’icône agrandit la carte elle-même.
  it("un seul contenu : le mot du texte est le lien, selon son genre, et l’icône ne l’ouvre pas", () => {
    const seen = (item: Partial<PillQuestion["items"][number]>, more: Partial<PillQuestion> = {}) => {
      const card = cardOf(asked({ items: [{ id: "x", title: "Accueil", ...item }], ...more }), drawn());
      return [card.toSee, card.canOpen, card.items?.map(({ title }) => title)];
    };
    const image = { label: "Accueil", body: "", image: "/accueil.png" };
    const link = (label: string) => ({ id: "x", label });
    expect(seen({ show: image })).toEqual([["Voici l’", link("image"), "."], undefined, []]);
    expect(seen({ show: image }, { question: "Cette maquette te va ?" })[0]).toEqual([
      "Voici la ",
      link("maquette"),
      ".",
    ]);
    const file = { path: "/devis.pdf", kind: "pdf" as const };
    expect(seen({ title: "Devis", show: { label: "Devis", body: "", file } })).toEqual([
      ["Voici le ", link("document"), "."],
      undefined,
      ["Devis"],
    ]);
    // Une lettre à valider : son début est sur la carte, son lien l’ouvre en entier.
    const action = { label: "Envoyer", irreversible: false };
    const letter = seen(
      { show: { label: "Devis", body: "Bonjour", action } },
      { sheet: { kind: "send", caption: "À Paul", body: "Bonjour" }, actions: [] },
    );
    expect(letter.slice(0, 2)).toEqual([["Voici le ", link("mail"), "."], false]);
  });

  it("plusieurs contenus : un lien par nom, ou le titre de chaque ligne", () => {
    const items = ["A · Encadré", "B · Étiquette"].map((title, at) => ({
      id: `m${at}`,
      title,
      show: { label: title, body: "", image: `/${at}.png` },
    }));
    const card = cardOf(asked({ question: "Quelle maquette ?", items }), drawn());
    expect(card.toSee).toEqual([
      "Voici les maquettes : ",
      { id: "m0", label: "A · Encadré" },
      ", ",
      { id: "m1", label: "B · Étiquette" },
      ".",
    ]);
    expect([card.items, card.images, card.canOpen, card.hasItemChoice]).toEqual([[], undefined, undefined, undefined]);
    // Des textes, ou des contenus décrits, gardent leurs lignes.
    const show = { label: "Comparatif", body: "42 prix changés" };
    const lined = cardOf(asked({ items: ["a", "b"].map((id) => ({ id, title: id, show })) }), drawn());
    expect(lined.toSee).toBeUndefined();
    expect(lined.items?.map(({ id, isLink }) => [id, isLink])).toEqual([
      ["a", true],
      ["b", true],
    ]);
  });

  it("la carte agrandie montre son texte, pas ses contenus ; un lien montre les contenus", () => {
    const items = [{ id: "m", title: "A", show: { label: "A", body: "", image: "/a.png" } }];
    const long = question({ full: "Le texte entier de la carte.", items });
    expect(contentsOf(long, "").map(({ id, show }) => [id, show.image])).toEqual([["", undefined]]);
    expect(contentsOf(long, "m").map(({ id }) => id)).toEqual(["m"]);
  });
});
