import { describe, expect, it } from "vitest";
import type { ResolvedFunction, Snapshot } from "../../lib/types";
import { calledByPages } from "./ModuleContents";

const fn = (id: string, skill?: string) => ({ reference: `pptx/${id}`, module: "pptx", id, skill }) as ResolvedFunction;
const snapshot = (pages: object[]) =>
  ({
    sections: [{ pages: pages.map((page) => ({ uses: {}, panel: null, ...page })) }],
    settingsPages: [],
  }) as unknown as Snapshot;

describe("calledByPages", () => {
  it("compte une page qui déclare la fonction, et une page agent qui l’offre ou suit le skill de son module", () => {
    expect(calledByPages(snapshot([{ module: "pptx", uses: { functions: ["resumer"] } }]), fn("resumer"))).toBe(true);
    expect(calledByPages(snapshot([{ module: "pptx" }]), fn("resumer"))).toBe(false);
    const agent = (functions: unknown[]) => ({ module: "pptx", agent: { instruction: "", functions } });
    expect(calledByPages(snapshot([agent([{ name: "resumer", input: {} }])]), fn("resumer"))).toBe(true);
    expect(calledByPages(snapshot([agent([])]), fn("resumer"))).toBe(false);
    // La page agent du module bâti sur le skill : son agent lance les fonctions du skill sans les offrir.
    expect(calledByPages(snapshot([agent([])]), fn("thumbnail", "pptx"))).toBe(true);
    expect(calledByPages(snapshot([{ ...agent([]), module: "autre" }]), fn("thumbnail", "pptx"))).toBe(false);
  });
});
