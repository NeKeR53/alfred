import { describe, expect, it, vi } from "vitest";

const calls: { command: string; args: Record<string, unknown> }[] = [];
let claims = true;
vi.mock("../lib/native", async (original) => ({
  ...(await original<typeof import("../lib/native")>()),
  invoke: vi.fn(async (command: string, args: Record<string, unknown> = {}) => {
    calls.push({ command, args });
    return command === "ui.claim" ? claims : null;
  }),
}));

window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;

const { claimCapture, HIDDEN_WINDOW, subjectLabel, toResource, withinHidden } = await import("./services");
const { useShell } = await import("./store");

describe("demande d’accord", () => {
  it("nomme le demandeur par son titre et par sa référence, que l’agent ne choisit pas", () => {
    useShell.setState({
      snapshot: {
        sections: [{ pages: [{ reference: "notes/liste", title: "Paramètres de sécurité" }] }],
        settingsPages: [],
        modules: [{ id: "notes", name: "Banque" }],
      },
    } as never);
    const page = { subject: { kind: "page", module: "notes", reference: "notes/liste" } };
    expect(subjectLabel(page)).toBe("La page « Paramètres de sécurité » (notes/liste)");
    const functions = { subject: { kind: "function", module: "notes", reference: "notes/*" } };
    expect(subjectLabel(functions)).toBe("Les fonctions du module « Banque » (notes)");
  });
});

describe("ressource demandée", () => {
  it("contracte « à le » et « à les »", () => {
    expect(toResource("le client HTTPBin")).toBe("au client HTTPBin");
    expect(toResource("les fonctions du module")).toBe("aux fonctions du module");
    expect(toResource("la fonction notes/compter")).toBe("à la fonction notes/compter");
  });
});

describe("capture demandée par l’agent", () => {
  it("se fait dans une fenêtre visible", async () => {
    calls.length = 0;
    expect(await claimCapture("r1", () => false)).toBe(true);
    expect(calls.map((call) => call.command)).toEqual(["ui.claim"]);
  });

  it("dans une fenêtre masquée, laisse passer une fenêtre visible, puis essaie quand même", async () => {
    vi.useFakeTimers();
    calls.length = 0;
    const claimed = claimCapture("r2", () => true);
    await vi.advanceTimersByTimeAsync(1500);
    expect(await claimed).toBe(true);
    vi.useRealTimers();
    expect(calls.map((call) => call.command)).toEqual(["ui.claim"]);
  });

  it("borne la capture d’une fenêtre masquée, au lieu d’attendre le délai du cœur", async () => {
    vi.useFakeTimers();
    const never = new Promise<string>(() => undefined);
    const hidden = withinHidden(never, 12_000, () => true);
    const failed = expect(hidden).rejects.toThrow(HIDDEN_WINDOW);
    await vi.advanceTimersByTimeAsync(12_000);
    await failed;
    vi.useRealTimers();
    expect(await withinHidden(Promise.resolve("image"), 12_000, () => true)).toBe("image");
    expect(await withinHidden(Promise.resolve("image"), 1, () => false)).toBe("image");
  });

  it("laisse la demande à une autre fenêtre qui l’a prise", async () => {
    claims = false;
    calls.length = 0;
    expect(await claimCapture("r3", () => false)).toBe(false);
    expect(calls.map((call) => call.command)).toEqual(["ui.claim"]);
    claims = true;
  });
});
