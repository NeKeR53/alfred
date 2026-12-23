import { expect, test, vi } from "vitest";

// Le magasin de la coquille lit le thème du système à son chargement ; jsdom n’a pas `matchMedia`.
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { activityItem } from "./Activities";
import type { Turn } from "./model";
import { turnToolCount, workingLabel } from "./Transcript";

const turn = (items: Turn["items"], endedAt?: number): Turn => ({
  id: "t",
  user: { text: "", attachments: [], contexts: [] },
  items,
  status: "done",
  startedAt: 0,
  endedAt,
});

test("un tour compte ses outils, sans la réflexion", () => {
  expect(
    turnToolCount(
      turn(
        [
          { kind: "activity", id: "a", activityKind: "analysis", title: "Analyse", status: "completed" },
          { kind: "activity", id: "b", activityKind: "command", title: "Commande", status: "completed" },
          { kind: "message", id: "m", content: "Fait." },
        ],
        80_000,
      ),
    ),
  ).toBe(1);
  expect(turnToolCount(turn([]))).toBe(0);
});

test("le travail en cours dit combien d’appels d’outils le tour a faits", () => {
  const runtime = { status: "responding" as const, approvals: [], questions: [], queued: [] };
  const command = (id: string, status: "running" | "completed") =>
    ({ kind: "activity", id, activityKind: "command", title: "Commande", status }) as const;
  expect(workingLabel(turn([]), runtime)).toBe("Travail en cours");
  expect(workingLabel(turn([command("a", "running")]), runtime)).toBe("Outil en cours : Commande · 1 appel d’outils");
  expect(workingLabel(turn([command("a", "completed"), command("b", "completed")]), runtime)).toBe(
    "Travail en cours · 2 appels d’outils",
  );
});

test("une activité devient une ligne Socle : type, verbe, objet, état et sortie", () => {
  expect(
    activityItem({
      kind: "activity",
      id: "a",
      activityKind: "command",
      title: "Commande",
      detail: '{"command":"ls -la"}',
      status: "completed",
      content: "total 0",
    }),
  ).toMatchObject({ id: "a", kind: "command", verb: "Exécuté", object: "ls -la", status: "done" });
  // La commande est déjà sur la ligne ; sans sortie, une commande trop longue pour elle se redonne au dépli.
  const long = `echo ${"x".repeat(120)}`;
  const command = (detail: string) =>
    activityItem({ kind: "activity", id: "a", activityKind: "command", title: "Commande", detail, status: "running" });
  expect(command("ls")).toMatchObject({ verb: "Lance", object: "ls" });
  expect(command("ls").detail).toBeUndefined();
  expect(command(long).detail).toBe(long);
  expect(
    activityItem({ kind: "activity", id: "b", activityKind: "file", title: "page.tsx", status: "running" }),
  ).toMatchObject({
    kind: "edit",
    verb: "page.tsx",
    status: "running",
  });
  expect(
    activityItem({ kind: "activity", id: "c", activityKind: "tool", title: "check", status: "failed" }),
  ).toMatchObject({
    kind: "other",
    status: "error",
  });
  expect(
    activityItem({ kind: "activity", id: "d", activityKind: "analysis", title: "Réflexion", status: "completed" }),
  ).toMatchObject({ kind: "think", verb: "Réflexion" });
  expect(
    activityItem({ kind: "activity", id: "e", activityKind: "command", title: "ls", status: "cancelled" as never }),
  ).toMatchObject({ verb: "ls", status: "stopped" });
});

test("chaque outil a le type de son icône : console, livre, crayon, dossier, loupe, globe, image, robot, clé", () => {
  const kind = (title: string, activityKind = "tool") =>
    activityItem({ kind: "activity", id: title, activityKind, title, status: "completed" } as never).kind;
  expect(kind("Bash")).toBe("command");
  expect(kind("PowerShell")).toBe("command");
  expect(kind("Read src/a.ts")).toBe("read");
  expect(kind("Edit src/a.ts")).toBe("edit");
  expect(kind("apply_patch")).toBe("edit");
  expect(kind("Glob **/*.ts")).toBe("list");
  expect(kind("Grep formatDate")).toBe("search");
  expect(kind("Génération d’image")).toBe("image");
  expect(kind("Recherche web", "search")).toBe("web");
  expect(kind("Agent · délégation", "agent")).toBe("delegate");
  expect(kind("Outil · github / create_issue")).toBe("other");
});
