import { SOCLE_LOCALES } from "socle-ui";
import { describe, expect, it } from "vitest";
import { ALFRED_LOCALES, alfredMessages } from ".";
import { fr } from "./locales/fr";

type Shape = Record<string, string>;

/** Forme d’un arbre de libellés : chaque chemin, avec le genre de sa valeur (texte, liste, fonction et son nombre d’arguments). */
function shape(value: unknown, path = "", out: Shape = {}): Shape {
  if (typeof value === "function") out[path] = `fonction(${value.length})`;
  else if (Array.isArray(value)) out[path] = `liste(${value.length})`;
  else if (typeof value === "object" && value !== null)
    for (const [key, child] of Object.entries(value)) shape(child, path ? `${path}.${key}` : key, out);
  else out[path] = typeof value;
  return out;
}

/** Libellés vides : un texte vide en français (description facultative) peut le rester ailleurs, pas l’inverse. */
function empties(value: unknown, path = "", out: string[] = []): string[] {
  if (value === "") out.push(path);
  else if (typeof value === "object" && value !== null && !Array.isArray(value))
    for (const [key, child] of Object.entries(value)) empties(child, path ? `${path}.${key}` : key, out);
  return out;
}

describe("langues d’Alfred", () => {
  it("chaque langue de socle-ui est inscrite, le français d’abord", () => {
    expect(ALFRED_LOCALES.map((entry) => entry.id).sort()).toEqual(SOCLE_LOCALES.map((locale) => locale.id).sort());
    expect(ALFRED_LOCALES[0]?.messages).toBe(fr);
  });

  for (const { id, messages } of ALFRED_LOCALES) {
    it(`${id} a exactement les clés et les arguments du français`, () => {
      expect(shape(messages)).toEqual(shape(fr));
      expect(empties(messages)).toEqual(empties(fr));
    });

    it(`${id} rend des textes sans « undefined » pour des arguments simples`, () => {
      const probe = (value: unknown): void => {
        if (typeof value === "function") {
          // « 2 » sert de texte comme de nombre : chaque argument reçoit une valeur plausible.
          const args = Array.from({ length: value.length }, () => "2");
          const text = (value as (...parts: unknown[]) => unknown)(...args);
          expect(typeof text).toBe("string");
          expect(String(text)).not.toMatch(/undefined|NaN|\[object/);
        } else if (typeof value === "object" && value !== null) Object.values(value).forEach(probe);
      };
      probe(messages);
    });
  }

  it("une langue inconnue rend le français", () => {
    expect(alfredMessages("xx")).toBe(fr);
  });
});
