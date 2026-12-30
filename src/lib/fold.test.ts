import { describe, expect, it } from "vitest";
import { fold, slugify } from "./fold";

describe("fold", () => {
  it("retire les accents et les majuscules", () => {
    expect(fold("Élève Ça Zürich")).toBe("eleve ca zurich");
    expect(slugify("  Jeton d’été !  ")).toBe("jeton-d-ete");
  });
});
