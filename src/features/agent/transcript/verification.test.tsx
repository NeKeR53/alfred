import { screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "../socle.test-helper";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));

import { pageCaptures } from "../lib/pageCaptures";
import { turnVerification } from "../lib/verification";
import type { Conversation, ConversationRuntime, Turn, TurnItem } from "../model";
import { Transcript } from "../Transcript";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

function conversation(turns: Turn[]): Conversation {
  return {
    id: "c1",
    title: "Tâches",
    provider: "claude",
    cwd: "/espace",
    autonomy: "ask",
    createdAt: 0,
    updatedAt: 0,
    archived: false,
    unread: false,
    started: true,
    turns,
  };
}

function turn(items: TurnItem[], patch: Partial<Turn> = {}): Turn {
  return {
    id: "t1",
    user: { text: "Fais la page", attachments: [], contexts: [] },
    items: [...items, { kind: "message", id: "fin", content: "La page est prête." }],
    status: "done",
    startedAt: 1_000,
    endedAt: 5_000,
    ...patch,
  };
}

beforeEach(() => {
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: { path: string }) =>
    command === "files.readImage" ? { dataUrl: `data:image/png;base64,${btoa(args.path)}` } : undefined,
  );
});

/** Sortie d’`alfred verify` telle que la CLI l’écrit (JSON trié par clé), dans une commande du shell (OpenCode). */
function verifyOutput(verified: boolean, report: string, capture = "/echanges/c1/captures/v.png") {
  return JSON.stringify(
    {
      capture,
      check: { ok: verified, next: "…" },
      file: capture,
      page: "taches/liste",
      report,
      screenshot: { capture, fullPage: true, title: "Tâches" },
      verified,
    },
    null,
    2,
  );
}

function command(id: string, line: string, content: string, status: "completed" | "failed" = "completed") {
  return {
    kind: "activity" as const,
    id,
    activityKind: "command" as const,
    title: "Commande",
    detail: `/bin/zsh -lc '${line}'`,
    content,
    status,
  };
}

const verifiedRun = command(
  "v1",
  "alfred verify taches/liste",
  verifyOutput(true, "Vérifié : `check` sans erreur ; capture prise, console sans erreur."),
);

describe("preuve de vérification d’un tour", () => {
  it("lit le verdict d’alfred verify, sous toute enveloppe, même tronqué au début", () => {
    expect(turnVerification(turn([verifiedRun]))).toEqual({
      verified: true,
      text: "Check sans erreur ; capture prise, console sans erreur.",
      source: "verify",
    });
    // Sortie enregistrée : seuls les 4 000 derniers caractères restent, le début du JSON est perdu.
    const clipped = {
      ...verifiedRun,
      content: `[…]\n${verifyOutput(false, "Non vérifié : capture impossible (fenêtre masquée).").slice(40)}`,
    };
    expect(turnVerification(turn([clipped]))).toMatchObject({
      verified: false,
      text: "Capture impossible (fenêtre masquée).",
    });
    // L’outil d’un harnais sans shell (Codex) compte aussi.
    const tool = { ...verifiedRun, activityKind: "tool" as const, title: "alfred_verify", detail: undefined };
    expect(turnVerification(turn([tool]))?.verified).toBe(true);
  });

  it("prend la dernière vérification, et à défaut le résultat de check", () => {
    const failed = command(
      "v0",
      "alfred verify taches/liste",
      verifyOutput(false, "Non vérifié : `check` signale des erreurs dans cette page."),
      "failed",
    );
    expect(turnVerification(turn([failed, verifiedRun]))?.verified).toBe(true);
    expect(turnVerification(turn([verifiedRun, failed]))).toMatchObject({
      verified: false,
      text: "Check signale des erreurs dans cette page.",
    });
    const checkKo = command(
      "c1",
      "alfred check --module taches",
      JSON.stringify({ ok: false, pages: [{ page: "taches/liste" }], tests: { failed: [] }, next: "…" }),
    );
    expect(turnVerification(turn([checkKo]))).toEqual({
      verified: false,
      text: "Check signale encore des problèmes : pages, tests.",
      source: "check",
    });
    const checkOk = command("c2", "alfred check --module taches", JSON.stringify({ ok: true, next: "…" }));
    expect(turnVerification(turn([checkOk]))).toMatchObject({ verified: false, source: "check" });
  });

  it("dit « Non vérifié » pour un tour qui a modifié l’espace sans rien vérifier, et rien pour une simple réponse", () => {
    expect(turnVerification(turn([], { changedFiles: ["modules/taches/pages/liste.tsx"] }))).toEqual({
      verified: false,
      text: "L’agent a modifié l’espace sans vérifier son travail.",
    });
    expect(turnVerification(turn([]))).toBeUndefined();
    expect(turnVerification(turn([verifiedRun], { status: "error" }))).toBeUndefined();
  });

  it("garde la capture d’alfred verify, même en échec", () => {
    const failed = command(
      "v0",
      "alfred verify taches/liste",
      verifyOutput(false, "Non vérifié : …", "/echanges/c1/captures/k.png"),
      "failed",
    );
    expect(pageCaptures(turn([verifiedRun, failed])).map((capture) => capture.image)).toEqual([
      "/echanges/c1/captures/v.png",
      "/echanges/c1/captures/k.png",
    ]);
  });

  it("montre la capture et le verdict au-dessus du compte rendu final", async () => {
    render(<Transcript conversation={conversation([turn([verifiedRun])])} runtime={idle} />);
    const verdict = await screen.findByText("Check sans erreur ; capture prise, console sans erreur.");
    expect(screen.getByText("Vérifié")).toBeInTheDocument();
    expect(await screen.findByLabelText("Captures de l’agent")).toBeInTheDocument();
    const reply = screen.getByText("La page est prête.");
    expect(verdict.compareDocumentPosition(reply) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("montre « Non vérifié » sur le dernier tour qui a modifié l’espace sans vérification", () => {
    render(<Transcript conversation={conversation([turn([], { changedFiles: ["a.tsx"] })])} runtime={idle} />);
    expect(screen.getByText("Non vérifié")).toBeInTheDocument();
    expect(screen.getByText("L’agent a modifié l’espace sans vérifier son travail.")).toBeInTheDocument();
  });
});
