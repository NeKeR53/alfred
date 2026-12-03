import { describe, expect, it } from "vitest";
import { sectionHues } from "./sectionHues";

const section = (id: string, color: string | null = null, instanceOf: string | null = null) => ({
  id,
  color,
  instanceOf,
});

describe("sectionHues", () => {
  it("garde la couleur de la section", () => {
    const list = [section("a/x", "green")];
    expect(sectionHues(list)(list[0])).toBe("green");
  });

  it("donne huit teintes différentes à huit sections sans couleur", () => {
    const list = "abcdefgh".split("").map((id) => section(`${id}/principal`));
    const hue = sectionHues(list);
    expect(new Set(list.map(hue)).size).toBe(8);
  });

  it("ne dépend pas de l’ordre du menu", () => {
    const list = ["perso/a", "maison/b", "histoires/c"].map((id) => section(id));
    const hue = sectionHues(list);
    const moved = sectionHues([...list].reverse());
    for (const one of list) expect(moved(one)).toBe(hue(one));
  });

  it("partage la teinte entre les copies d’une section, et ignore une couleur inconnue", () => {
    const list = [section("jira/t@1", null, "jira/t"), section("jira/t@2", null, "jira/t"), section("z/z", "mauve")];
    const hue = sectionHues(list);
    expect(hue(list[0])).toBe(hue(list[1]));
    expect(hue(list[2])).not.toBe("mauve");
  });
});
