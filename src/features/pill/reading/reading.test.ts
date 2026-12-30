/** Le rangement d’un contenu pour la grande vue (AP-124) : rien ne se perd, un envoi reste mot pour mot. */
import { describe, expect, it } from "vitest";
import type { PillShow } from "../core";
import { arrangementOf, excerptOf, headOf, knownDomains, readingOf } from "./arrange";
import { htmlToText, isHtml } from "./html";
import { filesOf, peopleOf, roleOf, signedLine } from "./people";
import { bare, documentText, literal, readMail, tidyBlocks, tidyLinks } from "./text";
import { shortWhen } from "./when";

const NONE = new Set<string>();
const mail = (body: string, more: Partial<PillShow> = {}): PillShow => ({
  label: "Objet",
  fields: [{ label: "De", value: "Paul Morel <paul@vega.example>" }],
  body,
  ...more,
});

describe("qui et quand", () => {
  it("les champs se reconnaissent dans les cinq langues", () => {
    expect(["De", "From", "Von", "Da"].map(roleOf)).toEqual(["from", "from", "from", "from"]);
    expect(["À", "To", "An", "Para", "A"].map(roleOf)).toEqual(["to", "to", "to", "to", "to"]);
    expect(["Copie cachée", "Bcc", "CCO", "Ccn"].map(roleOf)).toEqual(["bcc", "bcc", "bcc", "bcc"]);
    expect(roleOf("Pièces jointes")).toBe("files");
    expect(roleOf("Statut")).toBeUndefined();
  });

  it("une virgule dans un nom ne coupe personne en deux", () => {
    expect(peopleOf("Morel, Paul <paul@vega.example>, nadia@vega.example; Compta")).toEqual([
      { name: "Morel, Paul", address: "paul@vega.example" },
      { name: "nadia@vega.example", address: "nadia@vega.example" },
      { name: "Compta" },
    ]);
  });

  it("une pièce jointe garde son nom entier et sa taille", () => {
    expect(filesOf("facade.jpg (2,1 Mo), Devis v4 (signé).pdf (186 Ko)")).toEqual([
      { name: "facade.jpg", size: "2,1 Mo" },
      { name: "Devis v4 (signé).pdf", size: "186 Ko" },
    ]);
  });

  it("la petite ligne d’un mail se reconnaît ; celle d’un document reste telle quelle", () => {
    expect(signedLine("Paul Morel, 22 déc.")).toEqual({ from: { name: "Paul Morel" }, date: "22 déc." });
    expect(signedLine("lancement.md, 22 décembre")).toBeUndefined();
    const ticket = headOf(
      {
        label: "BOUT-415",
        caption: "Jira, aujourd’hui à 15:40",
        fields: [{ label: "Statut", value: "En cours" }],
        body: "x",
      },
      NONE,
    );
    expect(ticket).toMatchObject({
      caption: "Jira, aujourd’hui à 15:40",
      fields: [{ label: "Statut", value: "En cours" }],
    });
    expect(ticket.message).toBeUndefined();
  });

  it("la date est courte", () => {
    const now = new Date("2026-12-23T18:00:00");
    expect(shortWhen("aujourd’hui à 16:52", now)).toBe("16:52");
    expect(shortWhen("mar. 22 déc. 2026 à 18:04", now)).toBe("22 déc. 18:04");
    expect(shortWhen("2025-12-22 18:04", now)).toMatch(/22/);
    expect(shortWhen("hier", now)).toBe("hier");
  });
});

describe("un message à envoyer", () => {
  const show: PillShow = {
    label: "Réponse",
    fields: [
      { label: "À", value: "Claire <claire@vega.example>" },
      { label: "Cc", value: "Paul <paul@ailleurs.example>" },
      { label: "Cci", value: "Karim <karim@vega.example>" },
      { label: "Objet", value: "Re : Devis, avec la maintenance" },
      { label: "Pièces jointes", value: "devis.pdf (186 Ko)" },
    ],
    body: "Bonjour,\n\nhttps://vega.example/devis?id=4\n\n--\nAlexandre\nCe message est confidentiel.",
    action: { label: "Envoyer" },
  };

  it("garde son texte mot pour mot, signature et adresses comprises", () => {
    const reading = readingOf(show, NONE);
    expect(bare(reading.body)).toBe(show.body);
    expect(reading.rest).toBe("");
  });

  it("montre chaque destinataire, et d’office l’adresse d’un domaine jamais vu", () => {
    const { message, title, files } = headOf(show, new Set(["vega.example"]));
    expect(title).toBe("Re : Devis, avec la maintenance");
    expect(files).toEqual([{ name: "devis.pdf", size: "186 Ko" }]);
    expect(message).toMatchObject({
      isDraft: true,
      to: [{ name: "Claire", address: "claire@vega.example" }],
      cc: [{ name: "Paul", isAddressShown: true }],
      bcc: [{ name: "Karim", address: "karim@vega.example" }],
    });
    expect(message?.to?.[0]?.isAddressShown).toBeUndefined();
  });

  it("les domaines connus viennent des messages reçus, jamais de l’envoi", () => {
    expect([...knownDomains([show, mail("x")])]).toEqual(["vega.example"]);
    expect([...knownDomains([show])]).toEqual([]);
  });
});

describe("un message reçu", () => {
  it("le fil cité se déplie en messages, du plus récent au plus ancien", () => {
    const { body, earlier, rest } = readMail(
      "Oui.\n\nLe mar. 22 déc. 2026 à 11:20, Paul Morel <paul@vega.example> a écrit :\n> Le 18 ?\n>\n> De : Claire\n> Envoyé : lundi 21 décembre 2026\n> Objet : Date\n>\n> Quand ?",
    );
    expect(body).toBe("Oui.");
    expect(rest).toBe("");
    expect(earlier.map(({ author, body: text }) => [author, text])).toEqual([
      ["Paul Morel", "Le 18 ?"],
      ["Claire", "Quand ?"],
    ]);
    expect(earlier[0]?.header).toContain("paul@vega.example");
  });

  it("un trait suivi d’une liste sépare deux parties : rien ne se replie", () => {
    const { body, rest } = readMail("Bonjour,\n\nVoici le bilan.\n--\n- Toiture\n- Façade\n\nNadia");
    expect(rest).toBe("");
    for (const said of ["Toiture", "Façade", "Nadia"]) expect(body).toContain(said);
  });

  it("la signature et les mentions se replient, sans une ligne perdue", () => {
    const { body, rest } = readMail(
      "Bonjour,\n\nMerci.\n--\nPaul Morel\n06 00 00 00 12\nPensez à l’environnement avant d’imprimer.",
    );
    expect(body).toBe("Bonjour,\n\nMerci.");
    expect(rest).toBe("Paul Morel\n06 00 00 00 12\nPensez à l’environnement avant d’imprimer.");
  });

  it("un mail qui n’est qu’une mention reste lisible", () => {
    expect(readMail("Ne pas répondre.").body).toBe("Ne pas répondre.");
  });

  it("une phrase qui commence par « De : » n’est pas un message cité", () => {
    expect(readMail("De : la gare\nÀ : la mairie\nDurée : 10 min").earlier).toEqual([]);
  });

  it("les adresses longues deviennent des liens courts, l’adresse entière dessous", () => {
    expect(tidyLinks("Suivre mon colis<https://a.example/x?u=1>")).toBe("[Suivre mon colis](https://a.example/x?u=1)");
    expect(tidyLinks("Project: boutique ( https://git.example/b )")).toBe("Project: [boutique](https://git.example/b)");
    expect(tidyLinks("Voir https://www.a.example/x.")).toBe("Voir [a.example/…](https://www.a.example/x).");
    expect(tidyLinks("[Lire](https://a.example/x)")).toBe("[Lire](https://a.example/x)");
  });
});

describe("un mail en HTML", () => {
  const html =
    '<!doctype html><html><head><style>p{color:red}</style></head><body><img src="https://a.example/o.gif" width="1"><table><tr><td><h1>Titre</h1><p>Un <b>mot</b> &lt;ici&gt; 2 * 3&nbsp;<a href="https://a.example/l">Lire</a></p></td></tr></table><table><tr><th>Qui</th><th>Heures</th></tr><tr><td>Paul</td><td>42</td></tr></table><script>alert(1)</script><p style="display:none">caché</p></body></html>';

  it("se lit comme les autres : titres, liens et tableaux gardés, ni style ni script", () => {
    expect(isHtml(html)).toBe(true);
    expect(isHtml("Le `<div>` est vide")).toBe(false);
    expect(htmlToText(html)).toBe(
      "# Titre\n\nUn **mot** \\<ici\\> 2 \\* 3\u00a0[Lire](https://a.example/l)\n\n| Qui | Heures |\n| --- | --- |\n| Paul | 42 |",
    );
  });

  it("garde l’original à portée", () => {
    expect(readingOf(mail(html), NONE).original).toBe(html);
  });

  it("donne ses premiers mots sans lire tout le document", () => {
    expect(excerptOf(mail(html, { label: "Titre" }))).toMatch(/^Un mot/);
  });
});

describe("les autres contenus", () => {
  it("les champs en tête d’un ticket se replient, sauf ceux déjà montrés", () => {
    const { details, body } = readingOf(
      {
        label: "BOUT-415",
        fields: [{ label: "Statut", value: "En cours" }],
        body: "**Statut** : En cours | **Sprint** : 12\n\n## Description\n\nTexte",
      },
      NONE,
    );
    expect(details).toEqual([{ label: "Sprint", value: "12" }]);
    expect(body).toBe("## Description\n\nTexte");
  });

  it("une journée devient une ligne par rendez-vous ; une seule autre ligne et le texte reste", () => {
    const day = "- **09:00 - 09:30** : Point (Visio)\n- **10:00 - 10:30** : Démo";
    expect(readingOf({ label: "Jeudi", body: day }, NONE).agenda).toEqual([
      { time: "09:00 – 09:30", what: "Point", where: "Visio" },
      { time: "10:00 – 10:30", what: "Démo" },
    ]);
    expect(readingOf({ label: "Jeudi", body: `${day}\n\nBonne journée` }, NONE).agenda).toEqual([]);
  });
});

it("le contenu choisit sa vue", () => {
  const text = (id: string, action?: PillShow["action"]) => ({
    id,
    show: { label: id, body: "x", ...(action ? { action } : {}) },
  });
  const photo = { id: "p", show: { label: "p", body: "", image: "/p.jpg" } };
  const send = { label: "Envoyer" };
  expect(arrangementOf([text("a")], false)).toEqual({ arrangement: "stack" });
  expect(arrangementOf([text("a"), text("b", send)], true)).toEqual({ arrangement: "recall", mainId: "b" });
  expect(arrangementOf([text("a"), text("b")], true)).toEqual({ arrangement: "row" });
  expect(arrangementOf([text("a"), text("b", send)], false)).toEqual({ arrangement: "list" });
  expect(arrangementOf([text("a", send), text("b", send), text("c", send), text("d")], true)).toEqual({
    arrangement: "list",
  });
  expect(arrangementOf([photo, photo], false)).toEqual({ arrangement: "present" });
  // Un fichier, seul ou parmi des textes, a la visionneuse ; une maquette à juger garde sa feuille.
  const file = { id: "f", show: { label: "Revue.pptx", body: "", file: { path: "/tmp/Revue.pptx" } } };
  expect(arrangementOf([file], false)).toEqual({ arrangement: "present" });
  expect(arrangementOf([text("a"), file], false)).toEqual({ arrangement: "present" });
  const mockup = { id: "m", show: { label: "Maquette", body: "", image: "/tmp/m.png", action: { label: "Valider" } } };
  expect(arrangementOf([mockup], false)).toEqual({ arrangement: "stack" });
});

describe("du Markdown pour un document, un texte d’origine pour un mail", () => {
  it("les signes d’un mail restent des signes ; une vraie liste, un tableau et une adresse aussi", () => {
    const text = "# Attention\nGarde *tous* les _brouillons_ <version 2>\n2026. L’année\n--\n- a\n- b\n| x | y |";
    expect(literal(text)).toBe(
      "\\# Attention\nGarde \\*tous\\* les \\_brouillons\\_ \\<version 2>\n2026\\. L’année\n\\--\n- a\n- b\n| x | y |",
    );
    expect(bare(literal(text))).toBe(text);
    expect(literal("https://vega.example/a_b_*c - seul")).toBe("https://vega.example/a_b_*c - seul");
    expect(literal("- Paul")).toBe("\\- Paul");
    expect(literal("**Important**")).toBe("**Important**");
    expect(literal("**Important**", false)).toBe("\\*\\*Important\\*\\*");
    expect(literal("    quatre espaces")).toBe("\u00a0\u00a0\u00a0\u00a0quatre espaces");
    expect(readMail("Bonjour,\n# 3 est le bon\n\nPaul").body).toContain("\\# 3 est le bon");
  });

  it("un fichier Markdown recolle ses lignes coupées, sans toucher au code ni aux listes", () => {
    const long = "Le gros œuvre est fini et il reste la peinture, prévue le jeudi 14";
    expect(documentText(`---\nauteur: K\n---\n${long}\nJanvier.\n- a`, true)).toBe(`${long} Janvier.\n- a`);
    expect(documentText(`${long}\nJanvier.`, false)).toBe(`${long}\nJanvier.`);
    expect(documentText(`${long}\njanvier.`, false)).toBe(`${long} janvier.`);
    expect(documentText(`${long}\n- a`, true)).toBe(`${long}\n- a`);
    const code = "```yaml\na: 1\n---\n\n\nb: 2\n```";
    expect(tidyBlocks(documentText(code, true).split("\n"))).toBe(code);
  });
});
