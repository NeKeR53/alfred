import { expect, it } from "vitest";
import { cronDays, cronTime, withCronTime } from "../../../lib/cronTime";
import { ruleBlocks, withRules } from "./cardRules";

const texts = (instructions: string) => ruleBlocks(instructions).map((rule) => rule.text);
const NOTES = [
  "Tu tries les mails.",
  "",
  "- Jamais d’envoi sans accord.",
  "- Réponds court.",
  "  Deux phrases au plus.",
  "",
  "```sh",
  "gog mail list",
  "",
  "gog mail send",
  "```",
  "",
  "1. Lire",
  "2. Trier",
].join("\n");

it("une règle par puce ou paragraphe ; un bloc de code reste entier", () => {
  expect(texts(NOTES)).toEqual([
    "Tu tries les mails.",
    "Jamais d’envoi sans accord.",
    "Réponds court.\n  Deux phrases au plus.",
    "```sh\ngog mail list\n\ngog mail send\n```",
    "Lire",
    "Trier",
  ]);
  expect(texts("")).toEqual([]);
  // Rien de changé : le texte ne bouge pas d’un caractère.
  expect(withRules(NOTES, texts(NOTES))).toBe(NOTES);
});

it("modifier, retirer ou ajouter une règle ne touche pas aux autres", () => {
  const rules = texts(NOTES);
  expect(
    withRules(
      NOTES,
      rules.map((rule, rank) => (rank === 1 ? "Demande avant d’envoyer." : rule)),
    ),
  ).toBe(NOTES.replace("Jamais d’envoi sans accord.", "Demande avant d’envoyer."));
  expect(
    withRules(
      NOTES,
      rules.filter((_, rank) => rank !== 1),
    ),
  ).toBe(NOTES.replace("- Jamais d’envoi sans accord.\n", ""));
  expect(withRules(NOTES, [...rules, "Classer"])).toBe(`${NOTES}\n3. Classer`);
  expect(withRules("", ["Première"])).toBe("- Première");
  expect(withRules("Un paragraphe.", ["Un paragraphe.", "Un autre."])).toBe("Un paragraphe.\n\nUn autre.");
});

it("l’heure d’un planning se règle sans toucher à ses jours", () => {
  expect(cronTime("0 8 * * 1-5")).toBe("08:00");
  expect(cronTime("5 18 * * *")).toBe("18:05");
  for (const rich of ["*/10 * * * *", "0 8,12 * * *", "0 8-18 * * *", "0 25 * * *"])
    expect(cronTime(rich)).toBeUndefined();
  expect(withCronTime("0 8 * * 1-5", "09:15")).toBe("15 9 * * 1-5");
  expect(cronDays("0 8 * * *")).toBe("");
  expect(cronDays("0 8 * * 1-5")).toBe("lun. – ven.");
  expect(cronDays("0 8 * * 0,3")).toBe("dim., mer.");
  expect(cronDays("0 8 1 * *")).toBeUndefined();
});
