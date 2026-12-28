import { describe, expect, it } from "vitest";
import { readInline } from "./inlineText";
import cases from "./inlineText.cases.json";

describe("lecture des signes (AP-183)", () => {
  it.each(cases)("$why", ({ from, text, marks }) => {
    const read = readInline(from);
    // Le tableau garde un texte tel qu’il se montre : sans blanc au bord.
    expect(read.text).toBe(text.trim());
    const found = read.marks.map((mark) => `${mark.kind}:${read.text.slice(mark.from, mark.to)}`);
    expect(found.sort()).toEqual([...marks].sort());
  });
});
