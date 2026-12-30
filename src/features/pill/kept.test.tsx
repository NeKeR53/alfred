import { describe, expect, it } from "vitest";
import { newsOf } from "../../../tests/support/pillPlace";
import { messages } from "../../i18n";
import { cardOf, type Drawn } from "./cards";
import type { PillNotice } from "./core";

const kept = (patch: object, opened?: boolean) =>
  ({ ...newsOf(patch), seen: true, ...(opened ? { opened } : {}) }) as PillNotice;

const drawn = { team: { agents: [], own: [], alfred: { tasks: [] } }, labels: messages().pill } as unknown as Drawn;

describe("cartes « à retrouver » (AP-167)", () => {
  it("un contenu déjà montré le dit dans l’en-tête, avec son sujet", () => {
    expect(cardOf(kept({ title: "Mail de Paul" }, true), drawn).meta).toBe("déjà ouvert");
    expect(cardOf(kept({ title: "Mail de Paul", subject: "Devis" }, true), drawn).meta).toBe("Devis, déjà ouvert");
  });

  it("une information passée ne dit rien de plus", () => {
    expect(cardOf(kept({ title: "Relevé fait" }), drawn).meta).toBeUndefined();
  });
});
