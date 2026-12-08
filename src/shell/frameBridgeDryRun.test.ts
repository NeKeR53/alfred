import { beforeEach, describe, expect, it, vi } from "vitest";

const native = vi.hoisted(() => {
  // jsdom n’a pas `matchMedia`, que le magasin de la coque lit à sa création.
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/native")>()),
  invoke: native.invoke,
}));

import { type FrameIdentity, handleFrameRequest, takeDryRunRecord } from "./frameBridge";

// `alfred verify` appuie l’action principale dans un cadre d’essai : rien ne doit changer chez l’utilisateur.
const trial: FrameIdentity = { kind: "page", module: "notes", reference: "notes/liste", capture: true, dryRun: true };

beforeEach(() => {
  native.invoke.mockReset().mockResolvedValue([]);
  takeDryRunRecord(trial.reference);
});

describe("cadre d’essai", () => {
  it("laisse passer les lectures", async () => {
    await handleFrameRequest(trial, "db.query", { sql: "SELECT 1", params: [] });
    expect(native.invoke).toHaveBeenCalledWith("frame.db.query", expect.objectContaining({ sql: "SELECT 1" }));
    expect(takeDryRunRecord(trial.reference)).toEqual({ intercepted: [], errors: [] });
  });

  it("retient les écritures et note les notifications d’erreur", async () => {
    expect(await handleFrameRequest(trial, "db.execute", { sql: "DELETE FROM notes_notes" })).toBeNull();
    await handleFrameRequest(trial, "functions.call", { function: "publier", input: {} });
    await handleFrameRequest(trial, "shell.notify", {
      title: "Publication refusée",
      description: "réseau",
      tone: "error",
    });
    await handleFrameRequest(trial, "shell.notify", { title: "Publiée", tone: "success" });
    expect(native.invoke).not.toHaveBeenCalled();
    expect(takeDryRunRecord(trial.reference)).toEqual({
      intercepted: ["db.execute", "functions.call", "shell.notify"],
      errors: ["Publication refusée : réseau"],
    });
    expect(takeDryRunRecord(trial.reference)).toEqual({ intercepted: [], errors: [] });
  });

  it("ne touche pas un cadre ordinaire", async () => {
    await handleFrameRequest({ ...trial, dryRun: false }, "db.execute", { sql: "DELETE FROM notes_notes" });
    expect(native.invoke).toHaveBeenCalledWith(
      "frame.db.execute",
      expect.objectContaining({ sql: "DELETE FROM notes_notes" }),
    );
  });
});
