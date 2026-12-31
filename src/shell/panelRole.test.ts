import { describe, expect, it } from "vitest";
import { panelWithoutSelection } from "../app/SectionFrame";

describe("panneau de droite selon son usage", () => {
  it("cache un panneau de détail sans sélection, montre les autres usages tout de suite", () => {
    expect(panelWithoutSelection({})).toBe(false);
    expect(panelWithoutSelection({ panelRole: "detail" })).toBe(false);
    for (const panelRole of ["assistant", "tools", "preview", "activity"] as const) {
      expect(panelWithoutSelection({ panelRole })).toBe(true);
    }
  });
});
