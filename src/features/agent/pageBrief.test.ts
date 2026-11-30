import { afterEach, describe, expect, it, vi } from "vitest";
import { frameErrors } from "../../shell/frameErrors";
import { addFrameLog, frameLogs } from "../../shell/frameLogs";

vi.mock("../../lib/native", () => ({ invoke: vi.fn(async () => "Dossier de la page, préparé par Alfred") }));

const { pageBrief, pageRuntime } = await import("./pageBrief");

afterEach(() => {
  frameErrors.clear();
  frameLogs.clear();
});

describe("pageBrief", () => {
  it("dit qu’une page sans erreur ni console n’a rien à relire", () => {
    const text = pageRuntime("ventes/suivi");
    expect(text).toContain("Aucune erreur d’exécution");
    expect(text).toContain("Ne rappelle pas page_logs");
  });

  it("joint la dernière erreur et la fin de la console de la page seule", async () => {
    frameErrors.set("ventes/suivi", {
      phase: "runtime",
      file: "modules/ventes/pages/suivi.tsx",
      line: 12,
      column: 4,
      messageWithheld: true,
    });
    addFrameLog("ventes/suivi", "error", "[runtime] total is undefined");
    addFrameLog("ventes/autre", "error", "ailleurs");
    const text = await pageBrief("ventes/suivi");
    expect(text.startsWith("Dossier de la page, préparé par Alfred")).toBe(true);
    expect(text).toContain("runtime, modules/ventes/pages/suivi.tsx:12:4");
    expect(text).toContain("- [error] [runtime] total is undefined");
    expect(text).not.toContain("ailleurs");
  });
});
