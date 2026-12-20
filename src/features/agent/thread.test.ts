/**
 * Règles du fil d’un agent (AP-15) : quel fil ouvrir, quand changer de session, et ce qu’une session neuve reçoit.
 */
import { describe, expect, it, vi } from "vitest";

vi.hoisted(() => {
  // jsdom n’a pas `matchMedia`, que le magasin de la coquille lit à sa création.
  window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;
});

import type { Conversation, ConversationHeader, Turn } from "./model";
import {
  DEFAULT_SESSION_HOURS,
  freshSessionText,
  historyOf,
  MAX_DIGEST,
  MAX_SESSION_TURNS,
  RECENT_BYTES,
  recentHistory,
  sessionDigest,
  sessionHoursOf,
  sessionRotation,
  sessionTurns,
  threadOf,
} from "./thread";

const HOUR = 3_600_000;
const NOW = Date.UTC(2026, 11, 20, 12);

const turn = (id: string, text: string, reply: string, at = NOW - HOUR): Turn => ({
  id,
  user: { text, attachments: [], contexts: [] },
  items: reply ? [{ kind: "message", id: `${id}-m`, content: reply }] : [],
  status: "done",
  startedAt: at,
  endedAt: at,
});

const thread = (turns: Turn[], patch: Partial<Conversation> = {}): Conversation => ({
  id: "fil",
  title: "Alfred",
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: 1,
  updatedAt: 1,
  archived: false,
  unread: false,
  started: true,
  thread: true,
  turns,
  ...patch,
});

const header = (id: string, updatedAt: number, patch: Partial<ConversationHeader> = {}): ConversationHeader => ({
  id,
  title: id,
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: updatedAt,
  updatedAt,
  archived: false,
  unread: false,
  started: true,
  ...patch,
});

describe("fil d’un agent", () => {
  it("trouve le fil marqué ; sinon adopte la conversation la plus récente de l’agent, jamais une page ni une tâche", () => {
    const headers = [
      header("vieille", 1),
      header("recente", 5),
      header("page", 9, { origin: { reference: "x/y", title: "Y" } }),
      header("tache", 8, { parent: "recente" }),
      header("archivee", 10, { archived: true }),
      header("vide", 11, { started: false }),
      header("veille", 12, { agent: "veille" }),
    ];
    expect(threadOf(headers, "alfred").adopt?.id).toBe("recente");
    expect(threadOf(headers, "alfred").thread).toBeUndefined();
    expect(threadOf(headers, "veille").adopt?.id).toBe("veille");
    const marked = [...headers, header("fil", 2, { thread: true })];
    expect(threadOf(marked, "alfred")).toEqual({ thread: expect.objectContaining({ id: "fil" }) });
    // Un fil archivé n’est plus le fil : un autre est adopté, rien n’est supprimé.
    expect(threadOf([header("fil", 2, { thread: true, archived: true }), header("b", 1)], "alfred").adopt?.id).toBe(
      "b",
    );
    expect(threadOf([], "alfred")).toEqual({});
  });

  it("l’historique garde toutes les autres conversations de l’agent, sans le fil ni les archivées : rien ne se perd", () => {
    const headers = [
      header("fil", 9, { thread: true }),
      header("a", 1),
      header("pastille", 3),
      header("echanges", 4, { agent: "veille" }),
      header("auto", 5, { origin: { reference: "auto/x", title: "Auto" } }),
      header("archivee", 6, { archived: true }),
    ];
    // Une fiche retirée (Veille absente des agents au travail) : ses conversations reviennent à Alfred.
    expect(historyOf(headers, "alfred", [], "fil").map(({ id }) => id)).toEqual(["auto", "echanges", "pastille", "a"]);
    expect(historyOf(headers, "veille", [{ id: "veille" }], undefined).map(({ id }) => id)).toEqual(["echanges"]);
  });
});

describe("session neuve derrière le fil", () => {
  it("péremption : au-delà de 6 h depuis le dernier échange, pas avant ; le réglage la change", () => {
    const five = thread([turn("t1", "Un", "Réponse", NOW - 5 * HOUR)]);
    const seven = thread([turn("t1", "Un", "Réponse", NOW - 7 * HOUR)]);
    expect(DEFAULT_SESSION_HOURS).toBe(6);
    expect(sessionRotation(five, NOW)).toBeNull();
    expect(sessionRotation(seven, NOW)).toEqual({ reason: "stale" });
    expect(sessionRotation(five, NOW, 3)).toEqual({ reason: "stale" });
    expect(sessionRotation(seven, NOW, 12)).toBeNull();
  });

  it("fresh_start : l’agent a demandé une session neuve, avec son sujet", () => {
    const asked = thread([turn("t1", "Un", "Réponse")], { freshStart: { reason: "Factures de mars", at: NOW } });
    expect(sessionRotation(asked, NOW)).toEqual({ reason: "fresh", topic: "Factures de mars" });
  });

  it("contexte trop long : 40 tours depuis l’ouverture de la session, ou plus de 150 Ko de messages", () => {
    const many = Array.from({ length: MAX_SESSION_TURNS }, (_, index) => turn(`t${index}`, `Q${index}`, "R"));
    expect(sessionRotation(thread(many), NOW)).toEqual({ reason: "long" });
    // La session a commencé au tour 30 : 10 tours seulement.
    expect(
      sessionRotation(thread(many, { session: { turn: "t30", startedAt: NOW, reason: "stale" } }), NOW),
    ).toBeNull();
    const heavy = thread([turn("t1", "x".repeat(160_000), "Réponse")]);
    expect(sessionRotation(heavy, NOW)).toEqual({ reason: "long" });
  });

  it("seul un fil change de session : une conversation de page, une tâche ou un ancien échange gardent la leur", () => {
    const old = turn("t1", "Un", "Réponse", NOW - 48 * HOUR);
    expect(sessionRotation(thread([old], { thread: undefined }), NOW)).toBeNull();
    expect(sessionRotation(thread([]), NOW)).toBeNull();
  });

  it("la session en cours commence à son premier tour", () => {
    const turns = [turn("t1", "Un", "A"), turn("t2", "Deux", "B"), turn("t3", "Trois", "C")];
    const conversation = thread(turns, { session: { turn: "t2", startedAt: NOW, reason: "stale" } });
    expect(sessionTurns(conversation).map(({ id }) => id)).toEqual(["t2", "t3"]);
    expect(sessionTurns(conversation, "t3").map(({ id }) => id)).toEqual(["t2"]);
  });

  it("le relevé d’une session fermée est borné : 12 derniers échanges, 4 Ko au plus", () => {
    const turns = Array.from({ length: 30 }, (_, index) =>
      turn(`t${index}`, `Demande ${index} ${"d".repeat(300)}`, "r".repeat(500)),
    );
    const digest = sessionDigest(turns);
    expect(digest.length).toBeLessThanOrEqual(MAX_DIGEST);
    expect(digest).toContain("Demande 29");
    expect(digest).not.toContain("Demande 17 ");
    expect(digest.split("\n").every((line) => line.startsWith("- "))).toBe(true);
    expect(sessionDigest([])).toBe("");
  });

  it("une session neuve ne reçoit jamais l’ancienne conversation entière : 4 derniers tours, 6 Ko au plus", () => {
    const turns = Array.from({ length: 20 }, (_, index) => turn(`t${index}`, `Message ${index}`, `Réponse ${index}`));
    const recent = recentHistory(turns, "t19");
    expect(recent).toContain("Message 18");
    expect(recent).toContain("Message 15");
    expect(recent).not.toContain("Message 14");
    expect(recent).not.toContain("Message 19");
    const heavy = Array.from({ length: 4 }, (_, index) => turn(`h${index}`, "y".repeat(5_000), "z".repeat(5_000)));
    expect(new TextEncoder().encode(recentHistory(heavy)).length).toBeLessThanOrEqual(RECENT_BYTES);
  });

  it("la reprise dit pourquoi l’agent repart et joint ses résumés et sa mémoire, ou s’en passe", () => {
    const text = freshSessionText({ reason: "fresh", topic: "Voyage" }, NOW - 2 * HOUR, {
      summaries: "## 2026-12-19 — Factures\n\nRelances faites.",
      memory: "- Préférences : réponses courtes.",
    });
    expect(text).toContain("sujet nouveau");
    expect(text).toContain("Sujet : Voyage.");
    expect(text).toContain("Relances faites.");
    expect(text).toContain("réponses courtes");
    expect(text).toContain("n’est pas rejoué");
    // Cœur muet : la session part avec sa seule consigne.
    const bare = freshSessionText({ reason: "stale" }, undefined, undefined);
    expect(bare).toContain("le dernier échange est ancien");
    expect(bare).not.toContain("résumés de session");
  });

  it("le réglage de péremption est borné, 6 h par défaut", () => {
    expect(sessionHoursOf(null)).toBe(6);
    expect(sessionHoursOf("12")).toBe(6);
    expect(sessionHoursOf(0)).toBe(1);
    expect(sessionHoursOf(500)).toBe(72);
    expect(sessionHoursOf(12)).toBe(12);
  });
});
