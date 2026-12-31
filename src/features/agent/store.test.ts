import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import type { AppInfo, Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { clearPerformanceMonitor, readMonitor } from "../../shell/performance/performanceMonitor";
import { useShell } from "../../shell/store";
import { builtInAgents, type RosterAgent, rosterStore } from "../roster/store";
import { createSession, type HarnessEvent, type HarnessSession, type SessionOptions } from "./harness";
import {
  type Conversation,
  MAX_INSTRUCTIONS_BYTES,
  outgoingText,
  requestTurn,
  type Turn,
  type UserMessage,
  utf8Length,
  WORKER_TURN,
} from "./model";
import {
  checkAgentSilence,
  flushAgentUpdates,
  isPlanCall,
  releaseIdleAgentSessions,
  resetAgentEngine,
  tidyAgentThreads,
  useAgents,
  waitForTurn,
} from "./store";
import { runningLabel } from "./Transcript";
import { noteMirrors } from "./threadUpkeep";
import { tracesStore } from "./traces";

const native = vi.hoisted(() => {
  return { invoke: vi.fn(), onNativeEvent: vi.fn() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));
const system = vi.hoisted(() => ({ notifySystem: vi.fn(async () => true) }));
vi.mock("./systemNotification", () => ({ notifySystem: system.notifySystem }));
vi.mock("./harness", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./harness")>()),
  createSession: vi.fn(),
}));

/** Session de harnais simulée : le test émet les événements que l’adaptateur produirait. */
interface FakeSession {
  options: SessionOptions;
  session: Record<"send" | "steer" | "answer" | "stopTask" | "cancel" | "close", Mock>;
  emit: (event: HarnessEvent) => void;
}

let sessions: FakeSession[];
let commands: Array<[string, Record<string, unknown> | undefined]>;
/** Fichiers que le prochain tour aura changés, et numéro des photos de l’espace (`debut1`, `fin1`…). */
let nextFiles: string[];
let photos: number;
let endPhotos: number;
/**
 * Photo de fin du dernier tour de chaque conversation, comme la garde le cœur (`turn_photos.rs`) : le tour suivant
 * en part, et l’attend si elle n’est pas finie.
 */
let ends: Map<string, { turn: string; tree: Promise<string> }>;
/** Retient la prochaine photo de fin jusqu’à ce que le test la libère. */
let holdEnd: Promise<void> | undefined;
/** Raison donnée par `space.turnStart` pour un espace sans git ; `undefined` : la photo est prise. */
let noGit: string | undefined;

beforeEach(() => {
  sessions = [];
  commands = [];
  nextFiles = ["modules/factures/page.tsx"];
  photos = 0;
  endPhotos = 0;
  ends = new Map();
  holdEnd = undefined;
  noGit = undefined;
  native.onNativeEvent.mockReturnValue(() => undefined);
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    commands.push([command, args]);
    if (command === "space.turnStart") {
      if (noGit) return { tree: null, reason: noGit };
      const end = ends.get(String(args?.conversation));
      if (end && end.turn === args?.previous) return { tree: await end.tree, waitedMs: 0 };
      photos += 1;
      return { tree: `debut${photos}` };
    }
    if (command === "space.turnEnd") {
      if (noGit) return { tree: null, reason: noGit };
      endPhotos += 1;
      const tree = `fin${endPhotos}`;
      const done = (holdEnd ?? Promise.resolve()).then(() => tree);
      holdEnd = undefined;
      ends.set(String(args?.conversation), { turn: String(args?.turn), tree: done });
      return { tree: await done, late: false };
    }
    if (command === "space.turnChanges")
      return { files: nextFiles, lines: nextFiles.map(() => ({ added: 3, removed: 1 })) };
    // Le cœur oublie les photos de fin de l’espace remis en arrière.
    if (command === "space.undoTurn") ends.clear();
    return null;
  });
  vi.mocked(createSession).mockImplementation(async (options) => {
    const fake: FakeSession = {
      options,
      emit: (event) => options.onEvent(event),
      session: {
        send: vi.fn(async () => undefined),
        steer: vi.fn(async () => undefined),
        answer: vi.fn(async () => undefined),
        stopTask: vi.fn(async () => undefined),
        cancel: vi.fn(async () => undefined),
        // Comme les vrais adaptateurs : fermer la session annonce « closed ».
        close: vi.fn(async () => options.onEvent({ type: "status", status: "closed" })),
      },
    };
    sessions.push(fake);
    return fake.session as unknown as HarnessSession;
  });
  useShell.setState({
    snapshot: { path: "/espace", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
    info: { serverPort: 4100 } as AppInfo,
    view: { kind: "agent" },
  });
  resetAgentEngine();
  useAgents.setState({
    loaded: {},
    headers: [],
    runtime: {},
    activeId: null,
    ready: true,
    loadError: undefined,
    saveError: undefined,
    follow: {},
  });
});

const message = (text: string): UserMessage => ({ text, attachments: [], contexts: [] });
const conversation = (id: string) => useAgents.getState().loaded[id]!;
const lastTurn = (id: string) => conversation(id).turns.at(-1)!;
const runtime = (id: string) => useAgents.getState().runtime[id];
const called = (command: string) => commands.filter(([name]) => name === command).map(([, args]) => args);
/** État du dernier tour dans le dernier enregistrement : le départ d’un tour est écrit aussi, avant sa fin. */
const savedStatus = () =>
  (called("conversations.save").at(-1)?.conversation as { turns: Array<{ status: string }> } | undefined)?.turns.at(-1)
    ?.status;

function start(options: Parameters<ReturnType<typeof useAgents.getState>["create"]>[0] = {}) {
  const created = useAgents.getState().create({ provider: "codex", model: "gpt-5", autonomy: "ask", ...options });
  useAgents.setState({ activeId: created.id });
  return created.id;
}

/** Un tour complet : message envoyé, réponse, fin, puis photo de fin et fichiers changés (calculés après). */
async function answeredTurn(id: string, text: string, reply: string) {
  await useAgents.getState().send(id, message(text));
  const live = sessions.at(-1)!;
  const ended = waitForTurn(id);
  live.emit({ type: "status", status: "responding" });
  live.emit({ type: "message", itemId: `m-${text}`, content: reply, replace: true });
  live.emit({ type: "status", status: "idle" });
  await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
  await ended;
  return live;
}

describe("compte rendu dans la pastille (`pill.report`)", () => {
  /** L’utilisateur est dans Alfred, ou ailleurs. */
  const focus = (on: boolean) => vi.spyOn(document, "hasFocus").mockReturnValue(on);
  afterEach(() => vi.restoreAllMocks());

  /** Un tour mené à sa fin, enregistrement et annonces compris. */
  async function turnTo(id: string, reply: string, options?: { messageId?: string }) {
    await useAgents.getState().send(id, message("Fais-le"), options);
    const live = sessions.at(-1)!;
    if (reply) live.emit({ type: "message", itemId: "m1", content: reply, replace: true });
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await new Promise((resolve) => setTimeout(resolve, 20));
  }

  it("un travail fini que l’utilisateur ne regarde pas rend sa dernière réponse", async () => {
    focus(false);
    const id = start();
    await turnTo(id, "La page Builds est prête.");
    expect(called("pill.report")).toEqual([
      {
        conversation: id,
        turn: lastTurn(id).id,
        text: "La page Builds est prête.",
        since: expect.any(Number),
        asked: "Fais-le",
      },
    ]);
  });

  it("une question en bloc part avec la réponse entière, où le cœur lit ses choix (AP-150)", async () => {
    focus(false);
    const id = start();
    const reply =
      'Deux versions.\n\n```alfred-question\n{"question":"Laquelle garder ?","options":["Bleue","Verte"]}\n```';
    await turnTo(id, reply);
    expect(called("pill.report")).toEqual([
      expect.objectContaining({ conversation: id, text: "Laquelle garder ?", asks: true, written: reply }),
    ]);
  });

  it("rien quand la conversation est sous ses yeux ; une autre page affichée, le compte rendu part", async () => {
    focus(true);
    const id = start();
    await turnTo(id, "Fait.");
    expect(called("pill.report")).toEqual([]);
    commands.length = 0;
    useAgents.setState({ activeId: "autre" });
    await turnTo(id, "Fait encore.");
    expect(called("pill.report")).toEqual([
      { conversation: id, turn: lastTurn(id).id, text: "Fait encore.", since: expect.any(Number), asked: "Fais-le" },
    ]);
  });

  it("rien pour un délégué, une demande de la pastille ni un passage d’automatisation", async () => {
    focus(false);
    const delegate = start();
    useAgents.getState().update(delegate, { parent: "coord" });
    await turnTo(delegate, "Rapport");
    for (const messageId of ["pill-r1", "automation-r2"]) {
      commands.length = 0;
      await turnTo(start(), "Fait.", { messageId });
      expect(called("pill.report")).toEqual([]);
    }
    expect(called("pill.report")).toEqual([]);
  });

  it("rien pour un tour arrêté par l’utilisateur ; une panne sans réponse rend l’erreur", async () => {
    focus(false);
    const stopped = start();
    await useAgents.getState().send(stopped, message("Fais-le"));
    await useAgents.getState().cancel(stopped);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(called("pill.report")).toEqual([]);

    const broken = start();
    await useAgents.getState().send(broken, message("Fais-le"));
    sessions.at(-1)!.emit({ type: "error", message: "Le CLI s’est arrêté." });
    await vi.waitFor(() =>
      expect(called("pill.report")).toEqual([
        {
          conversation: broken,
          turn: lastTurn(broken).id,
          text: "Le CLI s’est arrêté.",
          since: expect.any(Number),
          failed: true,
          asked: "Fais-le",
        },
      ]),
    );
  });

  describe("la suite d’une question répondue (AP-182)", () => {
    const bell = () => useNotifications.getState();
    beforeEach(() => bell().clear());
    /** Le cœur reconnaît la suite : au compte rendu, ou à la question posée pour un tour de la pastille. */
    const settles = () => {
      const base = native.invoke.getMockImplementation()!;
      native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
        const known = await base(command, args);
        if (command === "pill.settled") return true;
        return command === "pill.report" ? { told: true, entrusted: false, settled: true } : known;
      });
    };

    for (const [what, messageId] of [
      ["un tour de mission", "task:m2:1"],
      ["la réponse dite à la pastille", "pill-r9"],
    ])
      it(`${what} finit sans ligne dans la cloche, même avec un long texte`, async () => {
        focus(false);
        const long = "Le devis est envoyé à Mme Martin. ".repeat(40);
        const id = start();
        useAgents.setState({ activeId: "autre" });
        // Le même tour, sans question avant lui, laisse sa ligne : sauf la réponse de la pastille, déjà dite.
        if (messageId.startsWith("task:")) {
          await turnTo(id, long, { messageId: `${messageId}0` });
          expect(bell().items).toHaveLength(1);
          bell().clear();
        }
        settles();
        await turnTo(id, long, { messageId });
        expect(bell().items).toEqual([]);
      });

    it("une panne garde sa ligne", async () => {
      focus(false);
      settles();
      const id = start();
      useAgents.setState({ activeId: "autre" });
      await useAgents.getState().send(id, message("Fais-le"), { messageId: "task:m3:1" });
      sessions.at(-1)!.emit({ type: "error", message: "Envoi refusé." });
      await vi.waitFor(() => expect(bell().items).toHaveLength(1));
    });
  });

  describe("une nouvelle se dit une seule fois, au bon endroit", () => {
    const bell = () => useNotifications.getState();
    beforeEach(() => {
      system.notifySystem.mockClear();
      bell().clear();
    });
    /** La pastille est là (`true`), n’a rien pu montrer (`false`), ou son appel échoue. */
    const pill = (told: boolean | Error) => {
      const base = native.invoke.getMockImplementation()!;
      native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
        const known = await base(command, args);
        if (command !== "pill.report") return known;
        if (told instanceof Error) throw told;
        return { told, entrusted: false };
      });
    };
    const ends: [string, (id: string) => Promise<void>, string][] = [
      ["un travail fini", (id) => turnTo(id, "La page est prête."), "success"],
      [
        "une question",
        (id) => turnTo(id, 'Laquelle ?\n```alfred-question\n{"question":"Quelle couleur ?"}\n```'),
        "warning",
      ],
      [
        "une panne",
        async (id) => {
          await useAgents.getState().send(id, message("Fais-le"));
          sessions.at(-1)!.emit({ type: "error", message: "Le CLI s’est arrêté." });
          await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
          await new Promise((resolve) => setTimeout(resolve, 20));
        },
        "error",
      ],
    ];
    // Alfred réduit ou en arrière-plan : sa fenêtre n’a pas le clavier. Ouvert sur autre chose : elle l’a.
    for (const [place, front] of [
      ["ouvert sur une autre page", true],
      ["réduit ou en arrière-plan", false],
    ] as const)
      for (const [what, run, tone] of ends)
        it(`Alfred ${place}, ${what} : la pastille, une ligne dans la cloche, rien d’autre`, async () => {
          focus(front);
          pill(true);
          const id = start();
          useAgents.setState({ activeId: "autre" });
          await run(id);
          expect(called("pill.report")).toHaveLength(1);
          expect(called("pill.report")[0]?.asks).toBe(tone === "warning" ? true : undefined);
          expect(bell().items.map((item) => item.tone)).toEqual([tone]);
          expect(bell().toasts).toEqual([]);
          expect(system.notifySystem).not.toHaveBeenCalled();
        });

    for (const absent of [false, new Error("Cœur en panne")])
      it(`sans pastille (${absent || "rien montré"}), la surimpression prend sa place, jamais le système`, async () => {
        focus(false);
        pill(absent);
        vi.spyOn(console, "warn").mockImplementation(() => undefined);
        const id = start();
        useAgents.setState({ activeId: "autre" });
        await turnTo(id, "La page est prête.");
        expect(system.notifySystem).not.toHaveBeenCalled();
        expect(bell().items).toHaveLength(1);
        expect(bell().toasts).toHaveLength(1);
      });

    it("la question d’une demande de la pastille est sa carte : le système ne la répète pas", async () => {
      focus(false);
      const id = start();
      useAgents.setState({ activeId: "autre" });
      await turnTo(id, 'Laquelle ?\n```alfred-question\n{"question":"Quelle couleur ?"}\n```', { messageId: "pill-q" });
      await vi.waitFor(() => expect(bell().items.map((item) => item.tone)).toEqual(["warning"]));
      expect(called("pill.report")).toEqual([]);
      expect([system.notifySystem.mock.calls.length, bell().toasts.length]).toEqual([0, 0]);
    });

    it("une carte d’accord déjà dans la pastille ne passe pas par le système ; une autre, si", async () => {
      focus(false);
      const id = start();
      useAgents.setState({ activeId: "autre" });
      await useAgents.getState().send(id, message("Fais-le"));
      const card = { id: "a1", title: "Envoyer le mail", options: [] };
      sessions.at(-1)!.emit({ type: "approval", request: { ...card, inPill: true } });
      expect([system.notifySystem.mock.calls.length, bell().items.length, bell().toasts.length]).toEqual([0, 1, 0]);
      const other = start();
      useAgents.setState({ activeId: "autre" });
      await useAgents.getState().send(other, message("Fais-le"));
      sessions.at(-1)!.emit({ type: "approval", request: card });
      expect([system.notifySystem.mock.calls.length, bell().items.length, bell().toasts.length]).toEqual([1, 2, 1]);
    });
  });

  it("un cœur qui ne répond jamais au compte rendu ne retient pas le message suivant", async () => {
    focus(false);
    const base = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation((command: string, args?: Record<string, unknown>) =>
      command === "pill.report" ? new Promise(() => undefined) : base(command, args),
    );
    const id = start();
    await turnTo(id, "Fait.");
    await useAgents.getState().send(id, message("Encore"));
    expect(sessions[0].session.send).toHaveBeenCalledTimes(2);
  });
});

describe("conversation d’agent · un tour", () => {
  it("ne fait relire AGENTS.md que hors de l’espace, où le harnais ne l’a pas chargé", async () => {
    const inside = start({ cwd: "/espace/modules/notes" });
    await useAgents.getState().send(inside, message("Bonjour"));
    expect(sessions.at(-1)!.options.instructions).toContain("déjà chargé le guide de l’espace");
    const outside = start({ cwd: "/ailleurs" });
    await useAgents.getState().send(outside, message("Bonjour"));
    expect(sessions.at(-1)!.options.instructions).toContain(
      "Lis /espace/AGENTS.md une seule fois dans cette conversation",
    );
  });

  it("donne à une conversation de page le skill de son module, à la place des consignes de construction", async () => {
    const skill = "Skill du module : « meteo ». Ne cherche aucun guide général.";
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      commands.push([command, args]);
      if (command === "agentPages.guide") return { instructions: args?.title === "Météo" ? skill : null };
      return null;
    });
    const page = start({ cwd: "/espace/modules/meteo", origin: { reference: "meteo/accueil", title: "Météo" } });
    await useAgents.getState().send(page, message("Quel temps demain ?"));
    expect(commands).toContainEqual(["agentPages.guide", { conversation: page, title: "Météo" }]);
    expect(sessions.at(-1)!.options.instructions).toContain(skill);
    expect(sessions.at(-1)!.options.instructions).not.toContain("alfred guide <intention>");
    expect(sessions.at(-1)!.options.instructions).not.toContain("alfred verify");
    // Module sans skill : les consignes habituelles restent.
    const other = start({ cwd: "/espace/modules/notes", origin: { reference: "notes/accueil", title: "Notes" } });
    await useAgents.getState().send(other, message("Bonjour"));
    expect(sessions.at(-1)!.options.instructions).toContain("alfred guide <intention>");
    // Une conversation libre ne demande rien.
    const free = start();
    await useAgents.getState().send(free, message("Bonjour"));
    expect(commands.filter(([command]) => command === "agentPages.guide")).toHaveLength(2);
  });

  it("donne à Builder la méthode pour construire et vérifier", async () => {
    const base = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
      command === "roster.bind" ? { instructions: "Tu es Builder." } : base(command, args),
    );
    const id = start({ agent: "builder" });
    await useAgents.getState().send(id, message("Ajoute une page Factures"));
    const live = sessions.at(-1)!;
    // La méthode : la marche à suivre de l’intention, puis l’index « besoin → fichier » ; le reste n’est pas recopié.
    expect(live.options.instructions).toContain("lance `alfred guide <intention>`");
    expect(live.options.instructions).toContain("prends le fichier du besoin dans l’index");
    // Agents et automatisations : Alfred, pas Builder (AP-37) ; le cœur le dit dans ses propres consignes.
    expect(live.options.instructions).not.toContain("automatiser");
    expect(live.options.instructions).not.toContain("(1) l’interface s’affiche tout de suite");
    // L’agent annonce ce qu’il va faire, puis pose un plan, même sans outil de liste de tâches (`alfred plan`).
    expect(live.options.instructions).toContain("ce que tu as compris");
    expect(live.options.instructions).toContain("`alfred plan`");
    // Pas de navigateur, même si les réglages personnels le demandent (Codex les suivait) ; chaque sortie dit la suite.
    expect(live.options.instructions).toContain("ni navigateur, ni chrome-ai, ni dev-browser");
    // Ni budget chiffré, ni interdiction de lire : l’agent pioche dans l’index.
    expect(live.options.instructions).not.toMatch(/appels au plus|Ne relis jamais|N’ouvre un guide/);
    expect(live.options.instructions).toContain("(`next`) : suis-la");
    // Jamais « c’est fait » sans preuve : `alfred verify`, et sa phrase `report` dans le compte rendu.
    expect(live.options.instructions).toContain("`alfred verify <module/page>`");
    expect(live.options.instructions).toContain("jamais « vérifié » sans preuve");
    // Les règles pour construire une page ne sont plus collées d’office : l’index les nomme (regles-page.md).
    expect(live.options.instructions).not.toContain("# Règles pour construire une page");
    expect(live.options.instructions?.length).toBeLessThan(3_500);
  });

  it("dit à Alfred de confier la construction à Builder, sans méthode pour construire (AP-35)", async () => {
    useShell.setState({ profile: "creator", creatorAccess: null } as never);
    const id = start();
    await useAgents.getState().send(id, message("Ajoute une page Factures"));
    const alfred = sessions.at(-1)!.options.instructions;
    expect(alfred).toContain("Construire n’est pas ton métier, c’est celui de Builder");
    expect(alfred).toContain("alfred send_to_agent --agent builder");
    expect(alfred).toContain("`alfred plan`");
    expect(alfred).not.toContain("alfred verify");
    // Sans le profil créateur, Builder ne travaille pas ici : Alfred le dit au lieu de promettre.
    useShell.setState({ profile: "user" } as never);
    const plain = start();
    await useAgents.getState().send(plain, message("Ajoute une page Factures"));
    expect(sessions.at(-1)!.options.instructions).toContain("demande le profil créateur");
    expect(sessions.at(-1)!.options.instructions).not.toContain("send_to_agent --agent builder");
    // Un travail confié ne confie pas à son tour.
    const delegate = start();
    useAgents.getState().update(delegate, { parent: plain });
    await useAgents.getState().send(delegate, message("Ajoute une page Factures"));
    expect(sessions.at(-1)!.options.instructions).toContain("rends `needs_information`");
  });

  it("Alfred délègue à l’agent du domaine, sinon fait une petite tâche ou lance un worker (AP-43, AP-45, AP-82)", async () => {
    const mails = {
      ...builtInAgents()[0],
      id: "mails",
      name: "Mails",
      mission: "Lit les mails et prépare les réponses.",
      builtIn: false,
      skills: ["olk"],
    };
    const instructions = async (agents: RosterAgent[]) => {
      rosterStore.useStore.setState({ data: { agents: [...builtInAgents(), ...agents], creator: false } });
      await useAgents.getState().send(start(), message("Prépare une réponse à ce mail"));
      return sessions.at(-1)!.options.instructions ?? "";
    };
    const covered = await instructions([mails]);
    expect(covered).toContain("Ta mission principale est de diriger");
    // La mission de l’agent est là : sans elle, Alfred ne sait pas qui couvre la demande.
    expect(covered).toContain("- Mails (`mails`) : Lit les mails et prépare les réponses. Skills : olk.");
    // Ce que ses skills savent faire décide, pas son nom (AP-85) : « lis mon calendrier » va à Mails, élargi.
    const able = await instructions([{ ...mails, covers: ["olk (Lit les mails Outlook et l’agenda.)"] }]);
    expect(able).toContain("Skills : olk (Lit les mails Outlook et l’agenda.).");
    expect(able).toContain("alfred widen_agent --id <id>");
    // Trier, puis l’agent du domaine, puis le worker.
    const order = ["Trie d’abord", "Un skill donné à un agent est à lui", "Tout le reste va à un worker"];
    const places = order.map((text) => covered.indexOf(text));
    expect(places.every((place, index) => place > (places[index - 1] ?? 0))).toBe(true);
    const alone = await instructions([]);
    expect(alone).toContain("Aucun agent de métier n’existe encore");
    expect(alone).toContain("Tout le reste va à un worker");
    expect(alone).toContain("`alfred propose_agent`");
    rosterStore.useStore.setState({ data: undefined });
  });

  it("Alfred trie puis confie avant d’enquêter ; délégué et page gardent leurs consignes (AP-138)", async () => {
    const mails = { ...builtInAgents()[0], id: "mails", name: "Mails", mission: "Lit les mails.", builtIn: false };
    const instructions = async (conversation: Record<string, unknown> = {}) => {
      const id = start();
      useAgents.getState().update(id, conversation);
      await useAgents.getState().send(id, message("Le bouton de la page Météo ne répond pas"));
      return sessions.at(-1)!.options.instructions ?? "";
    };
    // Règles 1 et 2 (trier, en direct), 5 (worker), 6 (deux commandes), 7 (fin du tour), 8 (plan).
    const common = [
      "Trie d’abord, avant toute lecture ou commande : en direct ou confié",
      "en une ou deux commandes rapides (15 s)",
      "Après deux commandes, confie la suite",
      "Tout le reste va à un worker (sous-agent de ton harnais, en arrière-plan)",
      "ni `ask_user`, ni `say`",
      "une phrase courte au plus, sans dire que c’est délégué, puis fin du tour, sans attendre (ni `task_status --wait`, ni le worker)",
      "missions en parallèle",
      "Plan pour ton propre travail seulement",
    ];
    for (const profile of ["creator", "user"]) {
      for (const agents of [[mails], []]) {
        useShell.setState({ profile, creatorAccess: null } as never);
        rosterStore.useStore.setState({ data: { agents: [...builtInAgents(), ...agents], creator: false } });
        const alfred = await instructions();
        for (const rule of common) expect(alfred).toContain(rule);
        // Règle 4 : l’agent du domaine tout de suite.
        expect(alfred.includes("tout de suite, sans rien lire, `alfred send_to_agent")).toBe(agents.length > 0);
        // Règle 3 : Builder tout de suite ; sans profil créateur, la phrase d’avant.
        if (profile === "creator") {
          expect(alfred).toContain("d’abord `alfred send_to_agent --agent builder`");
          expect(alfred).toContain("Ni enquête (journal, base), ni question avant : Builder enquête");
        } else expect(alfred).toContain("demande le profil créateur");
        expect(alfred).not.toContain("demande-la d’abord");
        expect(alfred).not.toContain("fais-la toi-même");
      }
    }
    useShell.setState({ profile: "creator", creatorAccess: null } as never);
    const delegate = await instructions({ parent: start() });
    const page = await instructions({ origin: { reference: "meteo/accueil", title: "Météo" } });
    for (const rule of common) {
      expect(delegate).not.toContain(rule);
      expect(page).not.toContain(rule);
    }
    expect(page).toContain("demande-la d’abord");
    rosterStore.useStore.setState({ data: undefined });
  });

  it("une session déjà ouverte apprend l’agent créé depuis, une seule fois (AP-45)", async () => {
    const mails = { ...builtInAgents()[0], id: "mails", name: "Mails", mission: "Lit les mails.", builtIn: false };
    rosterStore.useStore.setState({ data: { agents: builtInAgents(), creator: false } });
    const id = start();
    const sent = () => vi.mocked(sessions.at(-1)!.session.send).mock.calls.map(([text]) => text);
    const finish = () => sessions.at(-1)!.options.onEvent({ type: "status", status: "idle" } as never);
    await useAgents.getState().send(id, message("Bonjour"));
    // Session neuve : la règle est dans ses consignes, le message part tel quel.
    expect(sent()).toEqual(["Bonjour"]);
    finish();
    await vi.waitFor(() => expect(lastTurn(id).status).not.toBe("running"));
    rosterStore.useStore.setState({ data: { agents: [...builtInAgents(), mails], creator: false } });
    await useAgents.getState().send(id, message("Lis mes 10 derniers mails"));
    await vi.waitFor(() => expect(sent()).toHaveLength(2));
    expect(sent()[1]).toMatch(/^Lis mes 10 derniers mails\n/);
    expect(sent()[1]).toContain("- Mails (`mails`) : Lit les mails.");
    finish();
    await vi.waitFor(() => expect(lastTurn(id).status).not.toBe("running"));
    await useAgents.getState().send(id, message("Merci"));
    await vi.waitFor(() => expect(sent()).toHaveLength(3));
    expect(sent()[2]).toBe("Merci");
    rosterStore.useStore.setState({ data: undefined });
  });

  it("crée le tour, le remplit des événements du harnais, puis en fait un commit enregistré", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Ajoute une page Factures"));

    const [live] = sessions;
    expect(live.options).toMatchObject({
      provider: "codex",
      cwd: "/espace",
      spaceDir: "/espace",
      conversation: id,
      model: "gpt-5",
      autonomy: "ask",
      title: "Ajoute une page Factures",
    });
    // Le harnais charge déjà AGENTS.md : le faire relire coûtait une lecture à chaque message.
    expect(live.options.instructions).toContain("déjà chargé le guide de l’espace (/espace/AGENTS.md)");
    expect(live.options.instructions).not.toContain("Lis /espace/AGENTS.md");
    expect(live.options.instructions?.length).toBeLessThan(4_500);
    expect(live.session.send).toHaveBeenCalledWith("Ajoute une page Factures", [], lastTurn(id).id);
    expect(conversation(id)).toMatchObject({ title: "Ajoute une page Factures", started: true });
    expect(lastTurn(id)).toMatchObject({ status: "running", items: [] });

    live.emit({ type: "status", status: "responding" });
    live.emit({ type: "session", sessionId: "thr_1" });
    live.emit({ type: "message", itemId: "am_1", content: "Je lis " });
    live.emit({ type: "message", itemId: "am_1", content: "les règles." });
    live.emit({
      type: "activity",
      itemId: "cmd_1",
      kind: "command",
      title: "Commande",
      detail: "cat AGENTS.md",
      status: "running",
    });
    live.emit({ type: "activityDelta", itemId: "cmd_1", content: "# Règles" });
    live.emit({ type: "activity", itemId: "cmd_1", kind: "command", title: "Commande", status: "completed" });
    live.emit({ type: "message", itemId: "am_2", content: "Page créée.", replace: true });
    // Les fragments d’une réponse sont annoncés au plus toutes les 120 ms.
    flushAgentUpdates();
    expect(runtime(id).status).toBe("responding");
    expect(conversation(id).sessionId).toBe("thr_1");
    expect(lastTurn(id).items).toEqual([
      expect.objectContaining({ kind: "message", id: "am_1", content: "Je lis les règles." }),
      expect.objectContaining({
        kind: "activity",
        id: "cmd_1",
        detail: "cat AGENTS.md",
        content: "# Règles",
        status: "completed",
      }),
      expect.objectContaining({ kind: "message", id: "am_2", content: "Page créée." }),
    ]);

    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    // Deux photos de l’espace, sans commit : au début et à la fin du tour. La seconde complète le tour déjà fini ; les
    // fichiers changés se calculent ensuite entre les deux.
    await vi.waitFor(() => expect(savedStatus()).toBe("done"));
    expect(called("space.turnStart")).toHaveLength(1);
    expect(called("space.turnEnd")).toHaveLength(1);
    expect(called("space.turnChanges")).toEqual([{ before: "debut1", after: "fin1" }]);
    expect(called("space.commit")).toEqual([]);
    expect(lastTurn(id)).toMatchObject({
      snapshot: { before: "debut1", after: "fin1" },
      changedFiles: ["modules/factures/page.tsx"],
      changedLines: { "modules/factures/page.tsx": { added: 3, removed: 1 } },
    });
    expect(conversation(id).preview).toBe("Page créée.");
    expect(runtime(id).status).toBe("idle");
    const saved = called("conversations.save").at(-1)?.conversation as { id: string; turns: unknown[] };
    expect(saved).toMatchObject({
      id,
      turns: [expect.objectContaining({ status: "done", snapshot: { before: "debut1", after: "fin1" } })],
    });
  });

  it("ne garde pas de photo quand l’agent n’a rien modifié", async () => {
    nextFiles = [];
    const id = start();
    await answeredTurn(id, "Bonjour", "Bonjour !");
    expect(lastTurn(id).snapshot).toBeUndefined();
    expect(lastTurn(id).changedFiles).toBeUndefined();
  });

  it("dans un espace sans git, le tour dit qu’il ne pourra pas être annulé", async () => {
    noGit = "L’espace de travail n’est pas un dépôt git : Alfred ne peut pas annuler ce que l’agent y modifie.";
    const id = start();
    await answeredTurn(id, "Ajoute une page", "Fait.");
    expect(lastTurn(id)).toMatchObject({ status: "done", undoUnavailable: noGit });
    expect(lastTurn(id).snapshot).toBeUndefined();
    expect(called("space.turnEnd")).toEqual([]);
  });

  it("garde la session ouverte d’un message à l’autre", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    await answeredTurn(id, "Deux", "Réponse deux.");
    expect(createSession).toHaveBeenCalledTimes(1);
    expect(sessions[0].session.send).toHaveBeenCalledTimes(2);
    expect(conversation(id).turns.map((turn) => turn.status)).toEqual(["done", "done"]);
  });

  it("n’annonce une connexion qu’à l’ouverture de la session, pas à chaque message", async () => {
    const id = start();
    const first = useAgents.getState().send(id, message("Un"));
    expect(runtime(id)).toMatchObject({ status: "connecting", launching: true });
    await first;
    const live = sessions[0];
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    const second = useAgents.getState().send(id, message("Deux"));
    expect(runtime(id)).toMatchObject({ status: "connecting", launching: false });
    await second;
    expect(runningLabel(lastTurn(id), runtime(id)!)).toBe("Travail en cours");
    // Le harnais relance sa session : la connexion se montre de nouveau.
    live.emit({ type: "status", status: "connecting" });
    expect(runningLabel(lastTurn(id), runtime(id)!)).toBe("Connexion en cours");
  });

  it("une page modifiée sans « Vérifié » ne relance pas l’agent : le tour finit, l’encart « Non vérifié » signale", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Crée la page Factures"));
    sessions[0].emit({ type: "message", itemId: "m1", content: "C’est fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(conversation(id).turns).toHaveLength(1);
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
    expect(commands.some(([command]) => command.startsWith("agents.verifyGate"))).toBe(false);
  });

  it("une demande dictée garde sa réponse à voix haute quand un autre message la suit (AP-38)", async () => {
    // Un message attend dans la file : la réponse dictée se dit avant qu’il parte.
    const id = start();
    await useAgents.getState().send(id, { ...message("Quelle heure est-il ?"), spoken: true });
    await useAgents.getState().send(id, message("Deux"));
    sessions[0].emit({ type: "message", itemId: "m1", content: "Il est midi.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(conversation(id).turns).toHaveLength(2));
    expect(called("voice.reply.speak")).toMatchObject([
      {
        conversation: id,
        turn: conversation(id).turns[0].id,
        text: "Il est midi.",
        since: expect.any(Number),
        origin: "voice",
      },
    ]);
    // Le message suivant est tapé : le cœur le sait, et se tait (AP-134).
    sessions[0].emit({ type: "message", itemId: "m2", content: "Fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await vi.waitFor(() => expect(called("voice.reply.speak")).toHaveLength(2));
    expect(called("voice.reply.speak")[1]).toMatchObject({ text: "Fait.", origin: "typed" });
  });

  it("dit au cœur d’où vient la demande : voix, clavier ou fond, et la question qui bloque (AP-134)", async () => {
    const block = '\n```alfred-question\n{ "question": "Lequel ?" }\n```';
    const ended = async (
      user: Partial<UserMessage>,
      options?: { messageId?: string },
      content = "Fait.",
      of: Partial<Conversation> = {},
    ) => {
      const id = start();
      useAgents.setState((state) => ({ loaded: { ...state.loaded, [id]: { ...state.loaded[id], ...of } } }));
      await useAgents.getState().send(id, { ...message("Trouve un créneau"), ...user }, options);
      const session = sessions.at(-1);
      session?.emit({ type: "message", itemId: "m", content, replace: true });
      session?.emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
      await new Promise((resolve) => setTimeout(resolve, 20));
      return { id, said: called("voice.reply.speak").filter((args) => args?.conversation === id) };
    };
    expect((await ended({ spoken: true })).said).toMatchObject([{ origin: "voice" }]);
    const typed = await ended({}, undefined, `Deux créneaux.${block}`);
    expect(typed.said).toMatchObject([{ origin: "typed", question: "Lequel ?" }]);
    // Un passage, le message d’un autre agent, un suivi, une page : l’utilisateur n’attend rien.
    for (const messageId of ["automation-1", "lateral:1", "watch:1"])
      expect((await ended({}, { messageId })).said).toMatchObject([{ origin: "background" }]);
    const origin = { reference: "automation:releve", title: "Relevé" };
    expect((await ended({}, undefined, "Fait.", { origin })).said).toMatchObject([{ origin: "background" }]);
    // Une mission suit la demande de qui l’a confiée ; sa question va à lui.
    const mission = { task: "t1", coordinator: typed.id, from: "Alfred", to: "Mails" };
    const [entrusted] = (await ended({ mission }, { messageId: "mission-t1:1" }, `Deux.${block}`)).said;
    expect(entrusted).toMatchObject({ origin: "typed" });
    expect(entrusted).not.toHaveProperty("question");
    // Demande dite à la pastille : le cœur en dit la réponse lui-même.
    const contexts = [{ id: "v", title: "Demande vocale", text: "…" }];
    expect((await ended({ contexts }, { messageId: "pill-1" })).said).toEqual([]);
  });

  it("un message tapé glissé dans une réponse dictée ne la rend pas muette (AP-38)", async () => {
    const id = start();
    await useAgents.getState().send(id, { ...message("Cherche les tickets"), spoken: true });
    sessions[0].emit({ type: "status", status: "responding" });
    await useAgents.getState().send(id, message("Seulement les urgents"), { now: true });
    expect(sessions[0].session.steer).toHaveBeenCalled();
    sessions[0].emit({ type: "message", itemId: "m1", content: "Deux tickets urgents.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(called("voice.reply.speak")).toHaveLength(1));
    expect(called("voice.reply.speak")[0]).toMatchObject({ text: "Deux tickets urgents." });
  });

  it("une demande vocale de la pastille glissée dans une mission finit dans son propre tour, resté vocal (AP-153)", async () => {
    const id = start();
    const mission = { task: "t1", coordinator: "c", from: "Alfred", to: "T3 Code" };
    await useAgents.getState().send(id, { ...message("Range le dépôt"), mission }, { messageId: "mission-t1:1" });
    sessions[0].emit({ type: "status", status: "responding" });
    const contexts = [{ id: "v", title: "Demande vocale", text: "…" }];
    await useAgents
      .getState()
      .send(id, { ...message("Range aussi les fichiers"), contexts }, { now: true, messageId: "pill-r1" });
    expect(sessions[0].session.steer).toHaveBeenCalled();
    const ended = waitForTurn(id);
    const content = "<say>J’ai rangé les deux fichiers.</say>";
    sessions[0].emit({ type: "message", itemId: "m1", content, replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    const turn = await ended;
    expect(turn.id).toBe("pill-r1");
    expect(turn.user.contexts.map(({ title }) => title)).toContain("Demande vocale");
    expect(turn.user.mission).toBeUndefined();
    // La pastille la dit, avec le cœur : la coquille ne la redit pas.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(called("voice.reply.speak")).toEqual([]);
  });

  it("met en file un message écrit pendant que l’agent répond et l’envoie à la fin du tour", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    expect(conversation(id).turns).toHaveLength(1);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Deux"]);

    sessions[0].emit({ type: "message", itemId: "m1", content: "Réponse un.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(conversation(id).turns).toHaveLength(2));
    expect(conversation(id).turns[0].status).toBe("done");
    expect(lastTurn(id)).toMatchObject({ status: "running", user: { text: "Deux" } });
    expect(runtime(id).queued).toEqual([]);
    await vi.waitFor(() => expect(sessions[0].session.send).toHaveBeenCalledTimes(2));
  });

  it("glisse tout de suite un message dans la réponse en cours, comme OneApp avec Codex", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    await useAgents.getState().send(id, message("Plutôt ceci"), { now: true });
    expect(sessions[0].session.steer).toHaveBeenCalledWith("Plutôt ceci", [], expect.any(String));
    expect(runtime(id).queued).toEqual([]);
    expect(conversation(id).turns.map((turn) => turn.status)).toEqual(["done", "running"]);
    expect(lastTurn(id).user.text).toBe("Plutôt ceci");
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
  });

  it("garde le modèle que Claude Code déclare avoir lancé, sans changer le modèle choisi", async () => {
    const id = start({ provider: "claude", model: "opus" });
    await useAgents.getState().send(id, message("Bonjour"));
    // Choix changé pendant la réponse : la version lancée reste celle de la session ouverte.
    useAgents.getState().update(id, { model: "sonnet" });
    sessions[0].emit({ type: "model", model: "claude-opus-5-5" });
    expect(conversation(id)).toMatchObject({
      model: "sonnet",
      launched: { provider: "claude", asked: "opus", model: "claude-opus-5-5" },
    });
  });

  it("Claude Code : un message envoyé pendant le travail est glissé dans la réponse, sans l’arrêter", async () => {
    const id = start({ provider: "claude", model: "opus" });
    await useAgents.getState().send(id, message("Lance les trois commandes"));
    sessions[0].emit({ type: "status", status: "responding" });
    // Même avec une pièce jointe : Claude Code la reçoit comme un chemin dans le texte.
    await useAgents
      .getState()
      .send(
        id,
        { text: "Et regarde ça", attachments: [{ path: "/a.png", name: "a.png" }], contexts: [] },
        { now: true },
      );
    expect(sessions[0].session.steer).toHaveBeenCalledWith(
      expect.stringContaining("Et regarde ça"),
      [{ path: "/a.png", name: "a.png" }],
      expect.any(String),
    );
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
    expect(conversation(id).turns.map((turn) => turn.status)).toEqual(["done", "running"]);
  });

  it("un envoi que le harnais n’a pas confirmé n’arrête rien et ne part pas deux fois", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].session.steer.mockRejectedValueOnce(new Error("délai dépassé"));
    await useAgents.getState().send(id, message("Autre chose"), { now: true });
    const [queued] = runtime(id).queued;
    expect(queued).toMatchObject({ sending: true, immediate: true, unsure: true });
    // Une étape plus loin, il n’est pas renvoyé : seul l’accusé ou la fin du tour décide.
    sessions[0].emit({ type: "activity", itemId: "a", kind: "command", title: "Commande", status: "running" });
    await Promise.resolve();
    expect(sessions[0].session.steer).toHaveBeenCalledTimes(1);
    sessions[0].emit({ type: "delivery", clientId: queued.id, state: "received" });
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Autre chose"));
    expect(runtime(id).queued).toEqual([]);
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
    expect(sessions[0].session.close).not.toHaveBeenCalled();
  });

  it("sans accusé, le message douteux part à la fin du tour, une seule fois", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].session.steer.mockRejectedValueOnce(new Error("délai dépassé"));
    await useAgents.getState().send(id, message("Autre chose"), { now: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(sessions[0].session.send).toHaveBeenCalledTimes(2));
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Autre chose"]);
    expect(runtime(id).queued).toEqual([]);
  });

  it("un refus net fait attendre l’étape suivante, sans arrêter le travail", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].session.steer.mockRejectedValueOnce(new Error("Codex ne prépare plus de réponse à orienter."));
    await useAgents.getState().send(id, message("Deux"), { now: true });
    await useAgents.getState().send(id, message("Trois"), { now: true });
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Trois"));
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Deux", "Trois"]);
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
  });

  it("après une erreur, ferme la session et garde la file, comme OneApp", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    sessions[0].emit({ type: "error", message: "Le modèle a échoué." });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    await vi.waitFor(() => expect(sessions[0].session.close).toHaveBeenCalled());
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Deux"]);
    expect(conversation(id).turns).toHaveLength(1);
    // Le message suivant part dans une session neuve.
    await useAgents.getState().send(id, message("Trois"));
    await vi.waitFor(() => expect(sessions[1]?.session.send).toHaveBeenCalled());
  });

  it("rend un message retiré de la file", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    const [queued] = runtime(id).queued;
    expect(useAgents.getState().unqueue(id, queued.id)).toMatchObject({ text: "Deux" });
    expect(runtime(id).queued).toEqual([]);

    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    expect(conversation(id).turns).toHaveLength(1);
  });
});

describe("conversation d’agent · action préparée déjà faite (AP-111)", () => {
  it("reste dans le fil sans tour du modèle, et l’agent l’apprend une fois, avec le message suivant", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Prépare la réponse"));
    // Pendant une réponse : l’échange se range avant elle, sans la couper.
    await useAgents.getState().record(id, "pill-1", "Accord : « Envoyer » pour Paul.", "Envoyé à Paul");
    expect(lastTurn(id).status).toBe("running");
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    // Le même accord ne s’inscrit pas deux fois.
    await useAgents.getState().record(id, "pill-1", "Accord : « Envoyer » pour Paul.", "Envoyé à Paul");
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual(["pill-1", expect.any(String)]);
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);

    await useAgents.getState().send(id, message("Et Claire ?"));
    const sent = sessions[0].session.send.mock.calls.at(-1)?.[0] as string;
    expect(sent).toContain("Et Claire ?");
    expect(sent).toContain("ne la refais pas");
    expect(sent).toContain("Envoyé à Paul");
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await useAgents.getState().send(id, message("Merci"));
    expect(sessions[0].session.send.mock.calls.at(-1)?.[0]).toBe("Merci");
  });
});

describe("conversation d’agent · remise d’un message", () => {
  it("suit les accusés du harnais : en cours d’envoi, reçu, puis traité", async () => {
    const id = start({ provider: "opencode", model: "opencode/big-pickle" });
    await useAgents.getState().send(id, message("Bonjour"));
    const turnId = lastTurn(id).id;
    expect(lastTurn(id).delivery).toBe("sending");
    // Un accusé pour un autre message ne change rien ; un accusé « reçu » arrivé après « traité » non plus.
    sessions[0].emit({ type: "delivery", clientId: "autre", state: "received" });
    expect(lastTurn(id).delivery).toBe("sending");
    sessions[0].emit({ type: "delivery", clientId: turnId, state: "received" });
    expect(lastTurn(id).delivery).toBe("received");
    sessions[0].emit({ type: "delivery", clientId: turnId, state: "processing" });
    expect(lastTurn(id).delivery).toBeUndefined();
    sessions[0].emit({ type: "delivery", clientId: turnId, state: "received" });
    expect(lastTurn(id).delivery).toBeUndefined();
    expect(sessions[0].session.send).toHaveBeenCalledWith("Bonjour", [], turnId);
  });

  it("une première réponse vaut traitement, même sans accusé du harnais", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "message", itemId: "m1", content: "Je regarde.", replace: true });
    flushAgentUpdates();
    expect(lastTurn(id).delivery).toBeUndefined();
  });

  it("un message qui n’a pas pu partir est « non envoyé », et rien n’en reste à la fin du tour", async () => {
    vi.mocked(createSession).mockRejectedValueOnce(new Error("OpenCode n’a pas démarré son serveur local."));
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    expect(lastTurn(id)).toMatchObject({ undelivered: true, error: "OpenCode n’a pas démarré son serveur local." });
    expect(lastTurn(id).delivery).toBeUndefined();
  });

  it("un modèle refusé à la reprise n’est pas retenté dans une session neuve : « non envoyé » tout de suite", async () => {
    const id = start({ provider: "opencode", model: "opencode/disparu" });
    useAgents.getState().update(id, { sessionId: "ses_1" });
    const refused = Object.assign(new Error("Ce modèle n’est plus disponible dans OpenCode."), {
      detail: { kind: "settings" },
    });
    vi.mocked(createSession).mockRejectedValueOnce(refused);
    await useAgents.getState().send(id, message("Un"));
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    expect(createSession).toHaveBeenCalledTimes(1);
    expect(lastTurn(id)).toMatchObject({ undelivered: true, error: "Ce modèle n’est plus disponible dans OpenCode." });
    // La session reste celle du harnais : elle reprendra avec un autre modèle.
    expect(conversation(id).sessionId).toBe("ses_1");
  });

  it("un message reçu puis en échec n’est pas « non envoyé » : l’erreur est celle de la réponse", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "delivery", clientId: lastTurn(id).id, state: "received" });
    sessions[0].emit({ type: "error", message: "Le modèle a échoué." });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    expect(lastTurn(id).undelivered).toBeUndefined();
  });

  it("l’envoi part pendant la photo de l’espace, pas après", async () => {
    let release: (value: unknown) => void = () => undefined;
    const previous = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
      command === "space.turnStart" ? new Promise((resolve) => (release = resolve)) : previous(command, args),
    );
    const id = start();
    const sending = useAgents.getState().send(id, message("Un"));
    // La session s’ouvre déjà ; le message attend la photo.
    await vi.waitFor(() => expect(createSession).toHaveBeenCalledTimes(1));
    expect(sessions[0].session.send).not.toHaveBeenCalled();
    release({ tree: "debut1" });
    await sending;
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
  });

  it("arrêter pendant l’ouverture de la session ne laisse pas une session sourde au message suivant", async () => {
    let open: (value: HarnessSession) => void = () => undefined;
    const real = vi.mocked(createSession).getMockImplementation()!;
    vi.mocked(createSession).mockImplementationOnce((options) =>
      new Promise((resolve) => (open = (value) => resolve(value))).then(() => real(options)),
    );
    const id = start();
    const sending = useAgents.getState().send(id, message("Un"));
    await vi.waitFor(() => expect(createSession).toHaveBeenCalledTimes(1));
    await useAgents.getState().cancel(id);
    expect(lastTurn(id)).toMatchObject({ status: "cancelled" });
    open({} as HarnessSession);
    await sending;
    // La session ouverte trop tard est fermée, sans envoi ; le message suivant en ouvre une neuve qui répond.
    expect(sessions[0].session.send).not.toHaveBeenCalled();
    expect(sessions[0].session.close).toHaveBeenCalled();
    const live = await answeredTurn(id, "Deux", "Réponse deux.");
    expect(live).toBe(sessions[1]);
  });

  it("OpenCode : « Envoyer maintenant » glisse le message dans la réponse, qui le montre en cours d’envoi", async () => {
    const id = start({ provider: "opencode", model: "opencode/big-pickle" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    let accept: () => void = () => undefined;
    sessions[0].session.steer.mockImplementationOnce(
      (_text: string, _files: unknown, clientId: string) =>
        new Promise<void>((resolve) => {
          accept = () => {
            // OpenCode accuse réception sur son flux avant de rendre la réponse HTTP.
            sessions[0].emit({ type: "delivery", clientId, state: "received" });
            resolve();
          };
        }),
    );
    await useAgents.getState().send(id, message("Deux"));
    const [queued] = runtime(id).queued;
    const steering = useAgents.getState().sendQueuedNow(id, queued.id);
    await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
    accept();
    await steering;
    expect(runtime(id).queued).toEqual([]);
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
    expect(lastTurn(id)).toMatchObject({ id: queued.id, status: "running", delivery: "received" });
    sessions[0].emit({ type: "delivery", clientId: queued.id, state: "processing" });
    expect(lastTurn(id).delivery).toBeUndefined();
  });
});

describe("conversation d’agent · courses pendant l’orientation", () => {
  /** Orientation suspendue : le harnais n’a pas encore rendu la main. */
  function pendingSteer(fake: (typeof sessions)[number]) {
    let settle: (ok: boolean) => void = () => undefined;
    fake.session.steer.mockImplementationOnce(
      () => new Promise<void>((resolve, reject) => (settle = (ok) => (ok ? resolve() : reject(new Error("fermée"))))),
    );
    return (ok: boolean) => settle(ok);
  }

  for (const provider of ["opencode", "claude"] as const) {
    it(`${provider} : la fin qui arrive pendant l’envoi ne finit pas trop tôt, et rien n’est renvoyé`, async () => {
      const id = start({ provider });
      await useAgents.getState().send(id, message("Un"));
      sessions[0].emit({ type: "status", status: "responding" });
      const settle = pendingSteer(sessions[0]);
      let ended: Turn | undefined;
      void waitForTurn(id).then((turn) => (ended = turn));
      const sending = useAgents.getState().send(id, message("Deux"), { now: true });
      await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
      sessions[0].emit({ type: "status", status: "idle" });
      settle(true);
      await sending;
      expect(conversation(id).turns.map((turn) => turn.status)).toEqual(["done", "running"]);
      expect(runtime(id).status).toBe("responding");
      expect(ended).toBeUndefined();
      // Le harnais ouvre lui-même la suite.
      sessions[0].emit({ type: "message", itemId: "m2", content: "Deux fait.", replace: true });
      sessions[0].emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(ended?.user.text).toBe("Deux"));
      expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
      expect(runtime(id).queued).toEqual([]);
    });

    it(`${provider} : écrit juste avant la fin, la première fin n’est pas la sienne`, async () => {
      const id = start({ provider });
      await useAgents.getState().send(id, message("Un"));
      sessions[0].emit({ type: "status", status: "responding" });
      await useAgents.getState().send(id, message("Deux"), { now: true });
      sessions[0].emit({ type: "status", status: "idle" });
      expect(lastTurn(id)).toMatchObject({ status: "running", user: { text: "Deux" } });
      sessions[0].emit({ type: "message", itemId: "m2", content: "Deux fait.", replace: true });
      sessions[0].emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    });
  }

  /** La surveillance du silence, `ms` plus tard. */
  function later(ms: number) {
    const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + ms);
    checkAgentSilence();
    now.mockRestore();
  }

  /** Message glissé, pris dans la réponse en cours : une activité, la fin, puis plus rien. */
  async function absorbed() {
    const id = start({ provider: "claude" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    await useAgents.getState().send(id, message("Deux"), { now: true });
    sessions[0].emit({ type: "delivery", clientId: lastTurn(id).id, state: "received" });
    sessions[0].emit({ type: "activity", itemId: "a", kind: "command", title: "Commande", status: "completed" });
    sessions[0].emit({ type: "status", status: "idle" });
    return id;
  }

  /** Fin retenue puis prise faute de suite : la surveillance l’a jugée sans suite. */
  async function gaveUp() {
    const id = await absorbed();
    later(21_000);
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await vi.waitFor(() => expect(runtime(id).status).toBe("idle"));
    return id;
  }
  const reported = () => called("pill.report").map((args) => args?.text);
  const spokenTexts = () => called("voice.reply.speak").map((args) => args?.text);
  const texts = (turn: Turn) => turn.items.flatMap((item) => (item.kind === "message" ? [item.content] : []));

  it("une suite à 40 s rouvre le tour, s’affiche en entier et se dit une fois", async () => {
    useShell.setState({ view: { kind: "settings" } });
    const id = await gaveUp();
    expect(reported()).toEqual([]);
    expect(spokenTexts()).toEqual([]);
    expect(conversation(id).unread).toBeFalsy();
    later(40_000);
    sessions[0].emit({ type: "activity", itemId: "b", kind: "command", title: "Commande", status: "running" });
    expect(lastTurn(id)).toMatchObject({ status: "running", user: { text: "Deux" } });
    expect(lastTurn(id).endedAt).toBeUndefined();
    expect(runtime(id).status).toBe("responding");
    sessions[0].emit({ type: "message", itemId: "m2", content: "Deux fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(spokenTexts()).toEqual(["Deux fait."]));
    await vi.waitFor(() => expect(reported()).toEqual(["Deux fait."]));
    // La suite d’une fin déjà reçue est un texte neuf : sans identifiant, le cœur l’annonce (AP-161).
    expect(called("pill.report")[0]).not.toHaveProperty("turn");
    expect(lastTurn(id).status).toBe("done");
    expect(texts(lastTurn(id))).toEqual(["Deux fait."]);
    expect(conversation(id).turns).toHaveLength(2);
  });

  it("une suite à 40 s après un nouveau message reste à sa place, sans se mélanger", async () => {
    useShell.setState({ view: { kind: "settings" } });
    const id = await gaveUp();
    await useAgents.getState().send(id, message("Trois"), { now: true });
    const third = lastTurn(id).id;
    sessions[0].emit({ type: "message", itemId: "m2", content: "Deux fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(reported()).toEqual(["Deux fait."]));
    expect(lastTurn(id)).toMatchObject({ id: third, status: "running", items: [] });
    sessions[0].emit({ type: "delivery", clientId: third, state: "received" });
    sessions[0].emit({ type: "message", itemId: "m3", content: "Trois fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    expect(conversation(id).turns.map((turn) => [turn.user.text, texts(turn)])).toEqual([
      ["Un", []],
      ["Deux", ["Deux fait."]],
      ["Trois", ["Trois fait."]],
    ]);
  });

  // La pastille n’a pas d’accusé ; l’écho peut aussi arriver dès la lecture : rien ne départage alors les deux réponses.
  for (const [name, messageId] of [
    ["sans accusé (pastille)", "pill-trois"],
    ["avec un accusé rendu dès la lecture", "0b0e7c1a-1111-4222-8333-444455556666"],
  ])
    it(`message suivant ${name} : sa réponse n’est pas perdue après la suite tardive`, async () => {
      const id = await gaveUp();
      await useAgents.getState().send(id, message("Trois"), { now: true, messageId });
      if (!messageId.startsWith("pill")) sessions[0].emit({ type: "delivery", clientId: messageId, state: "received" });
      sessions[0].emit({ type: "message", itemId: "m2", content: "Deux fait.", replace: true });
      sessions[0].emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
      sessions[0].emit({ type: "message", itemId: "m3", content: "Trois fait.", replace: true });
      expect(lastTurn(id)).toMatchObject({ id: messageId, status: "running" });
      sessions[0].emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
      expect(texts(lastTurn(id))).toContain("Trois fait.");
    });

  it("un worker qui finit après la fin retenue a son tour, et un seul", async () => {
    const id = await gaveUp();
    const worker = {
      type: "task",
      taskId: "a1",
      kind: "agent",
      title: "Relire",
      background: true,
      stoppable: true,
    } as const;
    sessions[0].emit({ ...worker, status: "running", startedAt: Date.now() });
    sessions[0].emit({ ...worker, status: "completed", startedAt: Date.now(), endedAt: Date.now() });
    sessions[0].emit({ type: "message", itemId: "w", content: "Relu.", replace: true });
    expect(conversation(id).turns).toHaveLength(3);
    flushAgentUpdates();
    expect(conversation(id).turns[1].status).toBe("done");
    expect(texts(lastTurn(id))).toEqual(["Relu."]);
  });

  it("claude : absorbé sans texte, le tour finit quand rien ne suit la fin retenue", async () => {
    const id = await absorbed();
    let ended: Turn | undefined;
    void waitForTurn(id).then((turn) => (ended = turn));
    later(5_000);
    expect(lastTurn(id).status).toBe("running");
    later(21_000);
    await vi.waitFor(() => expect(ended?.status).toBe("done"));
    expect(lastTurn(id)).toMatchObject({ status: "done", user: { text: "Deux" } });
    expect(runtime(id).status).toBe("idle");
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
  });

  it("claude : le harnais reprend après la fin retenue, la réponse va dans le bon tour", async () => {
    const id = await absorbed();
    sessions[0].emit({ type: "activity", itemId: "b", kind: "command", title: "Commande", status: "running" });
    later(60_000);
    expect(lastTurn(id).status).toBe("running");
    sessions[0].emit({ type: "message", itemId: "m2", content: "Deux fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    expect(lastTurn(id).items).toContainEqual(expect.objectContaining({ content: "Deux fait." }));
    expect(conversation(id).turns).toHaveLength(2);
  });

  it("la fin arrivée pendant l’envoi, sans suite, finit aussi le tour", async () => {
    const id = start({ provider: "claude" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    const settle = pendingSteer(sessions[0]);
    const sending = useAgents.getState().send(id, message("Deux"), { now: true });
    await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
    sessions[0].emit({ type: "status", status: "idle" });
    settle(true);
    await sending;
    later(21_000);
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
  });

  for (const late of [false, true])
    it(`opencode : accusé « traité » ${late ? "après" : "pendant"} l’envoi, la première fin est la sienne`, async () => {
      const id = start({ provider: "opencode" });
      await useAgents.getState().send(id, message("Un"));
      sessions[0].emit({ type: "status", status: "responding" });
      sessions[0].session.steer.mockImplementationOnce(async (_text: string, _files: unknown, clientId: string) => {
        if (!late) sessions[0].emit({ type: "delivery", clientId, state: "processing" });
      });
      await useAgents.getState().send(id, message("Deux"), { now: true });
      if (late) sessions[0].emit({ type: "delivery", clientId: lastTurn(id).id, state: "processing" });
      sessions[0].emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    });

  it("codex : pris avant la fin, la réponse couvre le message et passe sous lui", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    const settle = pendingSteer(sessions[0]);
    let ended: Turn | undefined;
    void waitForTurn(id).then((turn) => (ended = turn));
    const sending = useAgents.getState().send(id, message("Deux"), { now: true });
    await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
    sessions[0].emit({ type: "message", itemId: "m1", content: "Un et deux.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    settle(true);
    await sending;
    await vi.waitFor(() => expect(ended?.user.text).toBe("Deux"));
    expect(ended?.items).toMatchObject([{ content: "Un et deux." }]);
    expect(conversation(id).turns.map((turn) => [turn.status, turn.items.length])).toEqual([
      ["done", 0],
      ["done", 1],
    ]);
  });

  it("une erreur pendant l’orientation rend le message à la file, prêt à repartir", async () => {
    const id = start({ provider: "opencode", model: "opencode/nemotron" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    const settle = pendingSteer(sessions[0]);
    await useAgents.getState().send(id, message("Deux"));
    const [queued] = runtime(id).queued;
    const steering = useAgents.getState().sendQueuedNow(id, queued.id);
    await vi.waitFor(() => expect(runtime(id).queued[0]?.sending).toBe(true));
    sessions[0].emit({ type: "error", message: "Free usage limit reached." });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    settle(true);
    await steering;
    // La session est fermée : le message n’est pas perdu, ni bloqué « en cours d’envoi ».
    expect(runtime(id).queued).toEqual([{ id: queued.id, message: queued.message }]);
    expect(conversation(id).turns).toHaveLength(1);
  });
});

describe("conversation d’agent · Entrée n’utilise jamais la file", () => {
  /** Relève chaque message montré dans la file (pas « en cours d’envoi »), à chaque changement du magasin. */
  function watchQueue(id: string) {
    const shown = new Set<string>();
    const record = () => {
      for (const item of useAgents.getState().runtime[id]?.queued ?? [])
        if (!item.sending) shown.add(item.message.text);
    };
    record();
    const stop = useAgents.subscribe(record);
    return { shown, stop };
  }

  /** Orientation suspendue : le harnais n’a pas encore rendu la main. */
  function pendingSteer(fake: (typeof sessions)[number]) {
    let settle: (ok: boolean) => void = () => undefined;
    fake.session.steer.mockImplementationOnce(
      () => new Promise<void>((resolve, reject) => (settle = (ok) => (ok ? resolve() : reject(new Error("non"))))),
    );
    return (ok: boolean) => settle(ok);
  }

  for (const provider of ["opencode", "codex", "claude"] as const) {
    it(`${provider} : un message envoyé par Entrée pendant une réponse est en cours d’envoi tout de suite, pas en file`, async () => {
      const id = start({ provider });
      await useAgents.getState().send(id, message("Un"));
      sessions[0].emit({ type: "status", status: "responding" });
      const settle = pendingSteer(sessions[0]);
      const watch = watchQueue(id);
      const sending = useAgents.getState().send(id, message("Deux"), { now: true });
      // Dès l’appui : en pointillés dans le relevé (« en cours d’envoi »), jamais dans la file.
      expect(runtime(id).queued).toEqual([expect.objectContaining({ sending: true, immediate: true })]);
      await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
      settle(true);
      await sending;
      watch.stop();
      expect(watch.shown.size).toBe(0);
      expect(lastTurn(id).user.text).toBe("Deux");
      expect(runtime(id).queued).toEqual([]);
    });
  }

  it("pendant un accord, il attend la réponse à l’accord puis part, sans rien arrêter", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].emit({ type: "approval", request: { id: "a1", title: "Commande", options: [] } });
    const watch = watchQueue(id);
    await useAgents.getState().send(id, message("Deux"), { now: true });
    await useAgents.getState().send(id, message("Trois"), { now: true });
    expect(sessions[0].session.steer).not.toHaveBeenCalled();
    expect(runtime(id).queued.map((item) => [item.message.text, item.sending])).toEqual([
      ["Deux", true],
      ["Trois", true],
    ]);
    await useAgents.getState().answerApproval(id, "a1", "allow");
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Trois"));
    watch.stop();
    expect(watch.shown.size).toBe(0);
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Deux", "Trois"]);
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
  });

  it("pendant l’ouverture de la session, il part dès qu’elle répond", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"), { now: true });
    expect(sessions[0].session.steer).not.toHaveBeenCalled();
    sessions[0].emit({ type: "status", status: "responding" });
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Deux"));
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
  });

  it("un compte rendu attend la fin, le message de l’utilisateur passe devant lui", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Compte rendu"), { messageId: "tache-1" });
    await useAgents.getState().send(id, message("Deux"), { now: true });
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Deux", "Compte rendu"]);
    sessions[0].emit({ type: "status", status: "responding" });
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Deux"));
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Compte rendu"]);
  });

  it("après « Arrêter », un message pas encore remis reste dans la file, sans partir seul", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"), { now: true });
    await useAgents.getState().cancel(id);
    expect(runtime(id).queued).toEqual([{ id: expect.any(String), message: message("Deux") }]);
    expect(conversation(id).turns).toHaveLength(1);
  });

  it("la session se ferme pendant l’orientation : le message suit la règle de la file", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    const settle = pendingSteer(sessions[0]);
    const sending = useAgents.getState().send(id, message("Deux"), { now: true });
    await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
    sessions[0].emit({ type: "error", message: "Free usage limit reached." });
    await vi.waitFor(() => expect(conversation(id).turns[0].status).toBe("error"));
    settle(true);
    await sending;
    expect(runtime(id).queued).toEqual([{ id: expect.any(String), message: message("Deux") }]);
    expect(conversation(id).turns).toHaveLength(1);
  });

  it("la réponse finit pendant l’orientation : le message part avant la file, qui reprend ensuite", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    await useAgents.getState().send(id, message("En file"));
    const settle = pendingSteer(sessions[0]);
    const sending = useAgents.getState().send(id, message("Tout de suite"), { now: true });
    await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
    sessions[0].emit({ type: "status", status: "idle" });
    // La fin attend de savoir à qui elle revient, et la file n’avance pas devant les mots de l’utilisateur.
    expect(conversation(id).turns).toHaveLength(1);
    settle(true);
    await sending;
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Tout de suite"]);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["En file"]);
  });

  it("deux Entrée rapides partent dans l’ordre, aucun ne se montre dans la file", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    const settle = pendingSteer(sessions[0]);
    const watch = watchQueue(id);
    const first = useAgents.getState().send(id, message("Deux"), { now: true });
    const second = useAgents.getState().send(id, message("Trois"), { now: true });
    expect(runtime(id).queued.every((item) => item.sending)).toBe(true);
    await vi.waitFor(() => expect(sessions[0].session.steer).toHaveBeenCalled());
    settle(true);
    await Promise.all([first, second]);
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Trois"));
    watch.stop();
    expect(watch.shown.size).toBe(0);
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Deux", "Trois"]);
  });

  it("au repos avec une file restée en attente, Entrée envoie ce message, pas le plus ancien de la file", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("En file"));
    sessions[0].emit({ type: "error", message: "Le modèle a échoué." });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    const watch = watchQueue(id);
    await useAgents.getState().send(id, message("Nouveau"), { now: true });
    watch.stop();
    expect(lastTurn(id)).toMatchObject({ status: "running", user: { text: "Nouveau" } });
    expect([...watch.shown]).toEqual(["En file"]);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["En file"]);
  });

  it("Ctrl+Entrée met en file : le message s’y montre et part à la fin de la réponse", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    await useAgents.getState().send(id, message("Plus tard"));
    expect(runtime(id).queued).toEqual([{ id: expect.any(String), message: message("Plus tard") }]);
    expect(sessions[0].session.steer).not.toHaveBeenCalled();
  });
});

describe("conversation d’agent · changement de réglages", () => {
  it("changer de modèle entre deux messages ferme l’ancienne session sans terminer le nouveau tour", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "thr_1" });

    useAgents.getState().update(id, { model: "gpt-5-mini" });
    await useAgents.getState().send(id, message("Deux"));

    // L’ancienne session annonce sa fermeture pendant que le nouveau tour démarre : ce n’est pas sa fin.
    expect(first.session.close).toHaveBeenCalledTimes(1);
    expect(sessions).toHaveLength(2);
    const second = sessions[1];
    expect(second.options).toMatchObject({ model: "gpt-5-mini", resumeSessionId: "thr_1" });
    expect(second.session.send).toHaveBeenCalledWith("Deux", [], lastTurn(id).id);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(lastTurn(id)).toMatchObject({ status: "running" });
    expect(lastTurn(id).error).toBeUndefined();

    // Un dernier événement de l’ancienne session ne touche pas non plus le tour.
    first.emit({ type: "error", message: "Codex s’est arrêté." });
    first.emit({ type: "status", status: "idle" });
    expect(lastTurn(id)).toMatchObject({ status: "running" });
    expect(lastTurn(id).error).toBeUndefined();

    second.emit({ type: "message", itemId: "m2", content: "Réponse deux.", replace: true });
    second.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    expect(conversation(id).turns.map((turn) => turn.status)).toEqual(["done", "done"]);
  });

  it("changer d’autonomie rouvre aussi la session", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    useAgents.getState().update(id, { autonomy: "auto" });
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions.map((live) => live.options.autonomy)).toEqual(["ask", "auto"]);
  });
});

describe("conversation d’agent · accords et erreurs", () => {
  const request = {
    id: "codex-41",
    title: "Exécuter une commande",
    detail: "rm -rf dist",
    options: [
      { id: "accept", label: "Autoriser", kind: "allow" as const },
      { id: "decline", label: "Refuser", kind: "deny" as const },
    ],
  };

  it("affiche la demande d’accord puis la retire une fois répondue", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Nettoie"));
    const [live] = sessions;
    live.emit({ type: "approval", request });
    expect(runtime(id).approvals).toEqual([request]);

    await useAgents.getState().answerApproval(id, "codex-41", "accept");
    expect(live.session.answer).toHaveBeenCalledWith("codex-41", "accept");
    expect(runtime(id).approvals).toEqual([]);
  });

  it("retire la demande que le harnais déclare close", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Nettoie"));
    sessions[0].emit({ type: "approval", request });
    sessions[0].emit({ type: "approvalClosed", id: "codex-41" });
    expect(runtime(id).approvals).toEqual([]);
  });

  it("termine le tour en erreur quand le harnais ne peut pas démarrer", async () => {
    vi.mocked(createSession).mockRejectedValueOnce(new Error("Codex n’est pas installé."));
    const id = start();
    await useAgents.getState().send(id, message("Bonjour"));
    expect(lastTurn(id)).toMatchObject({ status: "error", error: "Codex n’est pas installé." });
    expect(runtime(id).status).toBe("idle");
    expect(called("conversations.save")).not.toEqual([]);
  });

  it("termine le tour en erreur quand le harnais signale une erreur puis la fin", async () => {
    const id = start({ provider: "claude" });
    await useAgents.getState().send(id, message("Bonjour"));
    sessions[0].emit({ type: "error", message: "Claude Code n’a pas pu terminer sa réponse : Not logged in." });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    expect(lastTurn(id).error).toBe("Claude Code n’a pas pu terminer sa réponse : Not logged in.");
  });

  it("termine le tour en erreur à l’arrêt inattendu du harnais, puis rouvre une session au message suivant", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Bonjour"));
    sessions[0].emit({ type: "error", message: "Codex s’est arrêté. Envoyer un message relance la conversation." });
    sessions[0].emit({ type: "status", status: "closed" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    expect(runtime(id).status).toBe("idle");

    await useAgents.getState().send(id, message("Encore"));
    expect(sessions).toHaveLength(2);
  });

  it("annuler le tour d’un modifié remet l’espace par ses photos et les oublie", async () => {
    const id = start();
    await answeredTurn(id, "Ajoute une page", "Fait.");
    const turnId = lastTurn(id).id;
    await useAgents.getState().undoTurn(id, turnId);
    expect(called("space.undoTurn")).toEqual([{ before: "debut1", after: "fin1" }]);
    expect(lastTurn(id)).toMatchObject({ snapshot: undefined, changedFiles: undefined });
  });

  it("annuler une suite de tours les défait du plus récent au plus ancien", async () => {
    const id = start();
    await answeredTurn(id, "Ajoute une page", "Fait.");
    await answeredTurn(id, "Et une autre", "Fait aussi.");
    const turns = conversation(id).turns;
    await useAgents.getState().undoTurns(
      id,
      turns.map((turn) => turn.id),
    );
    // La photo de départ du second tour est la photo de fin du premier.
    expect(called("space.undoTurn")).toEqual([
      { before: "fin1", after: "fin2" },
      { before: "debut1", after: "fin1" },
    ]);
    expect(conversation(id).turns.every((turn) => turn.snapshot === undefined)).toBe(true);
  });

  it("un tour d’avant les photos, enregistré par un commit, s’annule par ce commit", async () => {
    const id = start();
    await answeredTurn(id, "Ajoute une page", "Fait.");
    const legacy = { ...lastTurn(id), snapshot: undefined, commit: "c0ffee1" };
    useAgents.setState((state) => ({
      loaded: { ...state.loaded, [id]: { ...conversation(id), turns: [legacy] } },
    }));
    await useAgents.getState().undoTurn(id, legacy.id);
    expect(called("space.undoTurn")).toEqual([{ commit: "c0ffee1" }]);
    expect(lastTurn(id).commit).toBeUndefined();
  });

  it("un échec en cours d’annulation garde annulables les tours qui n’ont pas été défaits", async () => {
    const id = start();
    await answeredTurn(id, "Ajoute une page", "Fait.");
    await answeredTurn(id, "Et une autre", "Fait aussi.");
    const base = native.invoke.getMockImplementation();
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "space.undoTurn" && args?.before === "debut1")
        throw new Error("Ces fichiers ont changé depuis la fin du tour : « a.md ». Rien n’a été annulé.");
      return base?.(command, args);
    });
    await expect(
      useAgents.getState().undoTurns(
        id,
        conversation(id).turns.map((turn) => turn.id),
      ),
    ).rejects.toThrow("Rien n’a été annulé");
    expect(conversation(id).turns.map((turn) => turn.snapshot?.after)).toEqual(["fin1", undefined]);
  });

  it("transmet l’interruption au harnais", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Long travail"));
    await useAgents.getState().cancel(id);
    expect(sessions[0].session.cancel).toHaveBeenCalledTimes(1);
  });
});

/**
 * Envoi d’un message : il n’attend ni une photo git neuve, ni le calcul des fichiers du tour précédent (T3 Code). Le
 * budget et l’abandon des photos lentes vivent dans le cœur (`turn_photos.rs`, testés en Rust) ; l’interface suit ce
 * qu’il répond.
 */
describe("conversation d’agent · envoi sans attente", () => {
  /** Le cœur répond à `space.turnStart` (ou `space.turnEnd`) par `answer`. */
  function coreAnswers(command: string, answer: (args?: Record<string, unknown>) => unknown) {
    const base = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (name: string, args?: Record<string, unknown>) => {
      if (name !== command) return base(name, args);
      commands.push([name, args]);
      return answer(args);
    });
  }

  it("le deuxième message part sans nouvelle photo git : sa photo de départ est la fin du tour précédent", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    await answeredTurn(id, "Deux", "Réponse deux.");
    const [first, second] = conversation(id).turns;
    expect(called("space.turnStart")).toEqual([
      { conversation: id, previous: undefined },
      { conversation: id, previous: first.id },
    ]);
    expect(called("space.turnEnd")).toEqual([
      { conversation: id, turn: first.id },
      { conversation: id, turn: second.id },
    ]);
    expect(photos).toBe(1);
    expect(conversation(id).turns.map((turn) => turn.snapshot)).toEqual([
      { before: "debut1", after: "fin1" },
      { before: "fin1", after: "fin2" },
    ]);
    expect(called("space.turnChanges")).toEqual([
      { before: "debut1", after: "fin1" },
      { before: "fin1", after: "fin2" },
    ]);
  });

  it("garde la photo de fin d’un tour qui n’a rien changé, pour le départ du suivant", async () => {
    nextFiles = [];
    const id = start();
    await answeredTurn(id, "Un", "Rien à faire.");
    expect(lastTurn(id).snapshot).toBeUndefined();
    nextFiles = ["a.md"];
    await answeredTurn(id, "Deux", "Fait.");
    expect(photos).toBe(1);
    expect(lastTurn(id).snapshot).toEqual({ before: "fin1", after: "fin2" });
  });

  it("le message n’attend pas le calcul des fichiers changés du tour précédent", async () => {
    const base = native.invoke.getMockImplementation()!;
    let release: (() => void) | undefined;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "space.turnChanges" && args?.after === "fin1")
        await new Promise<void>((resolve) => (release = resolve));
      return base(command, args);
    });
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "idle" });
    // Le calcul des fichiers du premier tour est en cours, et ne répond pas.
    await vi.waitFor(() => expect(release).toBeDefined());
    await useAgents.getState().send(id, message("Deux"), { now: true });
    expect(sessions[0].session.send).toHaveBeenCalledTimes(2);
    expect(lastTurn(id).snapshot).toEqual({ before: "fin1" });
    // Les fichiers du premier tour arrivent ensuite, sur le premier tour.
    release?.();
    await vi.waitFor(() => expect(conversation(id).turns[0].snapshot).toEqual({ before: "debut1", after: "fin1" }));
    expect(conversation(id).turns[0].changedFiles).toEqual(["modules/factures/page.tsx"]);
  });

  it("une photo de départ hors budget : le message part, sans annulation, et la photo de fin sert au suivant", async () => {
    coreAnswers("space.turnStart", (args) =>
      args?.previous ? { tree: "fin1", waitedMs: 0 } : { tree: null, slow: "timeout" },
    );
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
    expect(lastTurn(id).snapshot).toBeUndefined();
    expect(lastTurn(id).undoUnavailable).toBe(
      "Ce tour ne pourra pas être annulé : la photo de l’espace a pris plus de 5 s. Le bilan des fichiers de ce tour n’a pas pu être établi.",
    );
    const ended = waitForTurn(id);
    sessions[0].emit({ type: "status", status: "idle" });
    await ended;
    // Sans photo de départ, pas de bilan ; la photo de fin est prise quand même.
    expect(called("space.turnEnd")).toEqual([{ conversation: id, turn: lastTurn(id).id }]);
    expect(called("space.turnChanges")).toEqual([]);
    await useAgents.getState().send(id, message("Deux"));
    expect(lastTurn(id).snapshot).toEqual({ before: "fin1" });
  });

  it("après deux dépassements, le cœur ne prend plus de photo neuve : le tour le dit", async () => {
    coreAnswers("space.turnStart", () => ({ tree: null, slow: "skipped" }));
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
    expect(lastTurn(id).undoUnavailable).toBe(
      "Ce tour ne pourra pas être annulé : la photo de l’espace a dépassé 5 s deux fois, Alfred n’en prend plus de neuve. Le bilan des fichiers de ce tour n’a pas pu être établi.",
    );
  });

  it("une photo de fin qui a dépassé le budget du message suivant : le tour qu’elle clôt n’est plus annulable", async () => {
    coreAnswers("space.turnEnd", () => ({ tree: "fin1", late: true }));
    const id = start();
    await answeredTurn(id, "Un", "Fait.");
    expect(lastTurn(id).snapshot).toBeUndefined();
    expect(lastTurn(id).undoUnavailable).toBe(
      "Ce tour ne peut pas être annulé : la photo de l’espace a pris plus de 5 s. Le bilan des fichiers de ce tour n’a pas pu être établi.",
    );
    expect(called("space.turnChanges")).toEqual([]);
  });

  it("après une annulation, le tour suivant reprend une photo neuve", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Fait.");
    await useAgents.getState().undoTurn(id, lastTurn(id).id);
    await answeredTurn(id, "Deux", "Fait.");
    expect(photos).toBe(2);
    expect(lastTurn(id).snapshot).toEqual({ before: "debut2", after: "fin2" });
  });

  it("après un arrêt, la photo de départ attend que la photo de fin du tour arrêté soit demandée", async () => {
    const id = start({ provider: "opencode" });
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].emit({ type: "message", itemId: "m1", content: "Début", replace: true });
    await useAgents.getState().cancel(id);
    await useAgents.getState().send(id, message("Deux"), { now: true });
    await vi.waitFor(() => expect(called("space.turnStart")).toHaveLength(2));
    const names = commands
      .map(([name]) => name)
      .filter((name) => name === "space.turnStart" || name === "space.turnEnd");
    expect(names).toEqual(["space.turnStart", "space.turnEnd", "space.turnStart"]);
    expect(conversation(id).turns[1].snapshot?.before).toBe("fin1");
  });

  it("note chaque étape de l’envoi dans le moniteur de performance, sous les noms de OneApp", async () => {
    clearPerformanceMonitor();
    const id = start();
    await answeredTurn(id, "Un", "Fait.");
    await useAgents.getState().send(id, message("Deux"));
    const steps = readMonitor().events.filter((event) => event.kind === "agentSend");
    expect(new Set(steps.map((event) => event.subject))).toEqual(
      new Set(["baseline", "previousTurn", "session", "send"]),
    );
    // Deux messages : chaque étape deux fois, sauf l’attente du tour précédent (second message seulement).
    expect(steps.filter((event) => event.subject === "send")).toHaveLength(2);
    expect(steps.filter((event) => event.subject === "previousTurn")).toHaveLength(1);
    expect(steps.every((event) => event.durationMs >= 0)).toBe(true);
  });
});

/** Régressions corrigées dans `store.ts` : fin de tour unique et tour interrompu marqué annulé. */
describe("conversation d’agent · défauts connus", () => {
  it("deux fins de tour rapprochées ne prennent qu’une photo de fin", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Ajoute une page"));
    // Exemple réel : arrêt du processus (« closed ») puis rejet de `send`, ou « idle » puis « closed ».
    sessions[0].emit({ type: "status", status: "idle" });
    sessions[0].emit({ type: "status", status: "closed" });
    await vi.waitFor(() => expect(lastTurn(id).status).not.toBe("running"));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(called("space.turnEnd")).toHaveLength(1);
  });

  it("un tour interrompu par l’utilisateur est marqué annulé, pas terminé", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Long travail"));
    // Les harnais confirment l’interruption par un retour à « idle ».
    sessions[0].session.cancel.mockImplementation(async () => sessions[0].emit({ type: "status", status: "idle" }));
    await useAgents.getState().cancel(id);
    await vi.waitFor(() => expect(lastTurn(id).status).not.toBe("running"));
    expect(lastTurn(id).status).toBe("cancelled");
  });
});

describe("conversation d’agent · arrêt et message suivant", () => {
  /** Une réponse en cours d’écriture, prise par le modèle. */
  async function answering(provider: "claude" | "codex" | "opencode" = "opencode") {
    const id = start({ provider });
    await useAgents.getState().send(id, message("Premier"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].emit({
      type: "message",
      itemId: "m1",
      content: "Début",
      replace: true,
    });
    return id;
  }

  it("un message envoyé pendant la photo de fin a son propre tour et sa réponse", async () => {
    let release = () => {};
    holdEnd = new Promise<void>((resolve) => (release = resolve));
    const id = await answering();
    sessions[0].emit({ type: "status", status: "idle" });
    // La réponse est finie à l’écran sans attendre la photo.
    expect(lastTurn(id).status).toBe("done");
    expect(runtime(id).status).toBe("idle");

    const sending = useAgents.getState().send(id, message("Deuxième"), { now: true });
    expect(lastTurn(id)).toMatchObject({
      status: "running",
      user: { text: "Deuxième" },
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    // L’agent n’écrit pas pendant la photo du tour précédent : le message ne part qu’après.
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
    release();
    await sending;
    expect(sessions).toHaveLength(1);
    expect(sessions[0].session.send).toHaveBeenCalledTimes(2);
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].emit({
      type: "message",
      itemId: "m2",
      content: "Deuxième réponse",
      replace: true,
    });
    sessions[0].emit({ type: "status", status: "idle" });
    flushAgentUpdates();
    await vi.waitFor(() => expect(lastTurn(id).changedFiles).toBeDefined());
    expect(
      conversation(id).turns.map((turn) => [
        turn.status,
        turn.snapshot?.after,
        turn.items.map((item) => item.kind === "message" && item.content),
      ]),
    ).toEqual([
      ["done", "fin1", ["Début"]],
      ["done", "fin2", ["Deuxième réponse"]],
    ]);
  });

  it("garde la session arrêtée une fois l’arrêt confirmé : le message suivant y repart", async () => {
    const id = await answering();
    const [{ session, emit }] = sessions;
    session.cancel.mockImplementation(async () => {
      emit({
        type: "message",
        itemId: "m1",
        content: "Fin tardive",
        replace: true,
      });
      emit({ type: "error", message: "interrompu" });
      emit({ type: "status", status: "idle" });
      return true;
    });
    await useAgents.getState().cancel(id);
    expect(lastTurn(id)).toMatchObject({
      status: "cancelled",
      items: [{ content: "Début" }],
    });
    expect(lastTurn(id).error).toBeUndefined();

    await useAgents.getState().send(id, message("Deuxième"), { now: true });
    expect(sessions).toHaveLength(1);
    expect(session.close).not.toHaveBeenCalled();
    expect(session.send).toHaveBeenLastCalledWith("Deuxième", [], lastTurn(id).id);
    emit({ type: "message", itemId: "m2", content: "Réponse", replace: true });
    emit({ type: "status", status: "idle" });
    await vi.waitFor(() =>
      expect(lastTurn(id)).toMatchObject({
        status: "done",
        items: [{ content: "Réponse" }],
      }),
    );
  });

  it("ferme la session quand le harnais ne confirme pas l’arrêt, et le message suivant en ouvre une autre", async () => {
    const id = await answering();
    let answer = (_interrupted: boolean) => {};
    sessions[0].session.cancel.mockReturnValue(new Promise<boolean>((resolve) => (answer = resolve)));
    const cancelling = useAgents.getState().cancel(id);
    expect(lastTurn(id).status).toBe("cancelled");
    const sending = useAgents.getState().send(id, message("Deuxième"), { now: true });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(sessions).toHaveLength(1);
    answer(false);
    await cancelling;
    await sending;
    expect(sessions[0].session.close).toHaveBeenCalledTimes(1);
    expect(sessions).toHaveLength(2);
    expect(sessions[1].session.send).toHaveBeenCalledWith("Deuxième", [], lastTurn(id).id);
  });

  it("arrêter avec une commande de fond ferme la session : tout s’arrête", async () => {
    const id = await answering("claude");
    sessions[0].emit({
      type: "task",
      taskId: "b1",
      kind: "command",
      title: "npm run dev",
      background: true,
      status: "running",
      startedAt: 1,
      stoppable: true,
    });
    sessions[0].session.cancel.mockResolvedValue(true);
    await useAgents.getState().cancel(id);
    expect(sessions[0].session.close).toHaveBeenCalledTimes(1);
    expect(runtime(id).tasks?.b1.status).toBe("stopped");
  });
});

describe("conversation d’agent · fenêtre rechargée pendant un envoi", () => {
  /** Ce que le cœur garde : `conversations.save` y écrit, une fenêtre neuve le relit. */
  function disk() {
    const saved = new Map<string, string>();
    const base = native.invoke.getMockImplementation() as (
      command: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "conversations.save") {
        const written = args?.conversation as { id: string };
        saved.set(written.id, JSON.stringify(written));
      }
      if (command === "conversations.get") return JSON.parse(saved.get(String(args?.id)) ?? "null");
      return base(command, args);
    });
    return saved;
  }

  /** La fenêtre repart sans rien en mémoire. Son harnais, lui, a déjà reçu ce qui est parti. */
  function reload() {
    resetAgentEngine();
    useAgents.setState({ loaded: {}, runtime: {} });
  }

  const received = (text: string) =>
    sessions.flatMap(({ session }) => session.send.mock.calls).filter(([sent]) => String(sent).includes(text)).length;

  it("un message sorti de la file ne part pas une seconde fois", async () => {
    disk();
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"), { messageId: "pill-deux" });
    await useAgents.getState().send(id, message("Trois"), { messageId: "pill-trois" });
    // La fin du tour enregistre la file, puis « Deux » part. La fenêtre se recharge aussitôt.
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(received("Deux")).toBe(1));
    reload();
    await useAgents.getState().ensureLoaded(id);
    expect(lastTurn(id)).toMatchObject({ id: "pill-deux", status: "cancelled" });
    expect(runtime(id).queued.map((item) => item.id)).toEqual(["pill-trois"]);

    await useAgents.getState().send(id, message("Quatre"), { messageId: "pill-quatre" });
    await vi.waitFor(() => expect(received("Trois")).toBe(1));
    expect(received("Deux")).toBe(1);
  });

  it("un message glissé dans la réponse est enregistré dès que le harnais l’a pris", async () => {
    const saved = disk();
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    await useAgents.getState().send(id, message("Deux"), { messageId: "pill-deux" });
    await useAgents.getState().flush();
    await useAgents.getState().sendQueuedNow(id, "pill-deux");
    expect(sessions[0].session.steer).toHaveBeenCalledTimes(1);
    const written = JSON.parse(saved.get(id)!) as { turns: Array<{ id: string }>; queued?: unknown[] };
    expect(written.turns.at(-1)?.id).toBe("pill-deux");
    expect(written.queued).toBeUndefined();
  });

  it("un enregistrement refusé ne retient pas le message, et se dit", async () => {
    const base = native.invoke.getMockImplementation() as (command: string, args?: unknown) => Promise<unknown>;
    native.invoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === "conversations.save") throw new Error("disque plein");
      return base(command, args);
    });
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    expect(received("Un")).toBe(1);
    expect(useAgents.getState().saveError).toContain("disque plein");
  });
});

describe("lot 3 · envoi et file", () => {
  it("refuse un message vide et envoie « Analyse les fichiers joints. » pour des pièces jointes seules", async () => {
    const id = start();
    await expect(useAgents.getState().send(id, message("   "))).rejects.toThrow("Saisissez un message.");
    expect(conversation(id).turns).toEqual([]);

    const file = { path: "/espace/facture.pdf", name: "facture.pdf" };
    await useAgents.getState().send(id, { text: "", attachments: [file], contexts: [] });
    expect(sessions[0].session.send).toHaveBeenCalledWith("Analyse les fichiers joints.", [file], lastTurn(id).id);
    expect(lastTurn(id).user.text).toBe("Analyse les fichiers joints.");
  });

  it("transmet « Applique les références sélectionnées. » pour un message fait de références seules", async () => {
    const id = start();
    await useAgents.getState().send(id, {
      text: "",
      attachments: [],
      contexts: [],
      references: [{ kind: "command", name: "revue", path: "/espace/.claude/commands/revue.md" }],
    } as unknown as UserMessage);
    expect(sessions[0].session.send.mock.calls[0][0]).toMatch(/^Applique les références sélectionnées\./);
  });

  it("ignore un message déjà présent sous le même identifiant", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"), { messageId: "msg-1" });
    await useAgents.getState().send(id, message("Un"), { messageId: "msg-1" });
    expect(conversation(id).turns).toHaveLength(1);
    expect(lastTurn(id).id).toBe("msg-1");
    await useAgents.getState().send(id, message("Deux"), { messageId: "msg-2" });
    await useAgents.getState().send(id, message("Deux"), { messageId: "msg-2" });
    expect(runtime(id).queued.map((item) => item.id)).toEqual(["msg-2"]);
  });

  it("plafonne la file à 50 messages", async () => {
    const id = start();
    await useAgents.getState().send(id, message("En cours"));
    for (let index = 0; index < 50; index += 1) await useAgents.getState().send(id, message(`File ${index}`));
    await expect(useAgents.getState().send(id, message("De trop"))).rejects.toThrow(
      "La file contient déjà 50 messages.",
    );
    expect(runtime(id).queued).toHaveLength(50);
  });

  it("réordonne la file, et ignore un ordre qui ne la reprend pas en entier", async () => {
    const id = start();
    await useAgents.getState().send(id, message("En cours"));
    for (const text of ["A", "B", "C"]) await useAgents.getState().send(id, message(text));
    const ids = runtime(id).queued.map((item) => item.id);
    useAgents.getState().reorderQueued(id, [ids[2], ids[0], ids[1]]);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["C", "A", "B"]);
    useAgents.getState().reorderQueued(id, [ids[0], ids[1]]);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["C", "A", "B"]);
    useAgents.getState().moveQueued(id, ids[1], -1);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["C", "B", "A"]);
    useAgents.getState().moveQueued(id, ids[2], -1);
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["C", "B", "A"]);
  });

  it("demande au relevé de se recoller en bas à chaque envoi", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    expect(useAgents.getState().follow[id]).toBe(2);
  });

  it("renvoie un message du fil tel quel, et le met en file pendant une réponse", async () => {
    const id = start();
    const file = { path: "/espace/a.png", name: "a.png" };
    await useAgents.getState().send(id, { text: "Regarde", attachments: [file], contexts: [] });
    const first = lastTurn(id).id;
    await useAgents.getState().resend(id, first);
    expect(runtime(id).queued.map((item) => item.message)).toEqual([
      { text: "Regarde", attachments: [file], contexts: [] },
    ]);
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(conversation(id).turns).toHaveLength(2));
    expect(lastTurn(id).user).toEqual({ text: "Regarde", attachments: [file], contexts: [] });
    await expect(useAgents.getState().resend(id, "inconnu")).rejects.toThrow("Ce message n’existe plus.");
  });
});

describe("lot 3 · repartir d’ici", () => {
  it("depuis un message : reprend le fil avant lui et rend le message pour la saisie", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    await answeredTurn(id, "Deux", "Réponse deux.");
    const second = conversation(id).turns[1];

    const { id: forkId, draft } = await useAgents.getState().fork(id, second.id, "user");
    expect(draft).toEqual(second.user);
    expect(useAgents.getState().activeId).toBe(forkId);
    expect(conversation(forkId)).toMatchObject({
      title: "Un · reprise",
      started: true,
      forkedFrom: { id, title: "Un" },
      provider: "codex",
      model: "gpt-5",
    });
    expect(conversation(forkId).turns.map((turn) => turn.user.text)).toEqual(["Un"]);
    expect(conversation(forkId).sessionId).toBeUndefined();

    // Sa première session reçoit l’historique, sans reprendre la session du harnais d’origine.
    await useAgents.getState().send(forkId, message("Trois"));
    const live = sessions.at(-1)!;
    expect(live.options.resumeSessionId).toBeUndefined();
    expect(live.options.history).toContain("Historique de cette conversation");
    expect(live.options.history).toContain("Réponse un.");
    expect(live.options.history).not.toContain("Réponse deux.");
    expect(live.options.history).not.toContain('"content":"Trois"');
  });

  it("change de harnais en cours de conversation : la session suivante rejoue l’historique, comme OneApp", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    sessions[0].emit({ type: "session", sessionId: "claude-1" });
    await useAgents
      .getState()
      .update(id, { provider: "codex", model: undefined, effort: undefined, sessionId: undefined });
    await useAgents.getState().send(id, message("Deux"));
    const live = sessions.at(-1)!;
    expect(live.options.provider).toBe("codex");
    expect(live.options.resumeSessionId).toBeUndefined();
    expect(live.options.history).toContain("Réponse un.");
  });

  it("depuis une réponse : reprend le fil jusqu’à elle", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    await answeredTurn(id, "Deux", "Réponse deux.");
    const { id: forkId, draft } = await useAgents.getState().fork(id, conversation(id).turns[1].id, "reply");
    expect(draft).toBeUndefined();
    expect(conversation(forkId).turns.map((turn) => turn.user.text)).toEqual(["Un", "Deux"]);
  });
});

describe("lot 3 · enregistrement et chargement", () => {
  it("expose l’échec d’enregistrement et l’efface quand un nouvel essai réussit", async () => {
    const id = start();
    let failing = true;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      commands.push([command, args]);
      if (command === "conversations.save" && failing) throw new Error("disque plein");
      return null;
    });
    await useAgents.getState().rename(id, "Factures");
    expect(useAgents.getState().saveError).toBe("Les conversations n’ont pas pu être enregistrées : disque plein");
    await expect(useAgents.getState().flush()).rejects.toThrow("disque plein");

    failing = false;
    await useAgents.getState().retrySave();
    expect(useAgents.getState().saveError).toBeUndefined();
    expect(called("conversations.save").at(-1)).toMatchObject({ conversation: { id, title: "Factures" } });
  });

  it("expose l’échec de chargement et n’écrit rien d’ici le nouvel essai", async () => {
    useAgents.setState({ ready: false });
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      commands.push([command, args]);
      if (command === "conversations.list") throw new Error("base verrouillée");
      return null;
    });
    await useAgents.getState().load();
    expect(useAgents.getState()).toMatchObject({
      ready: false,
      loadError:
        "Impossible de charger les conversations enregistrées. Vos données sont conservées ; réessayez le chargement.",
    });
    const id = start();
    await useAgents.getState().rename(id, "Factures");
    expect(called("conversations.save")).toEqual([]);

    native.invoke.mockImplementation(async (command: string) => (command === "conversations.list" ? [] : null));
    await useAgents.getState().retryLoad();
    expect(useAgents.getState()).toMatchObject({ ready: true, loadError: undefined });
  });

  it("refuse un historique mal formé", async () => {
    native.invoke.mockImplementation(async (command: string) =>
      command === "conversations.list" ? [{ id: "x", title: 3 }] : null,
    );
    await useAgents.getState().load();
    expect(useAgents.getState().loadError).toMatch(/réessayez le chargement/);
  });

  it("marque arrêté, avec un message, un tour resté en cours à la fermeture", async () => {
    const saved = {
      id: "c1",
      title: "Factures",
      provider: "codex",
      cwd: "/espace",
      autonomy: "ask",
      createdAt: 1,
      updatedAt: 2,
      archived: false,
      unread: false,
      started: true,
      turns: [
        {
          id: "t1",
          user: { text: "Fais-le", attachments: [], contexts: [] },
          items: [],
          status: "running",
          startedAt: 1,
        },
      ],
    };
    native.invoke.mockImplementation(async (command: string) => (command === "conversations.get" ? saved : null));
    await useAgents.getState().ensureLoaded("c1");
    expect(lastTurn("c1")).toMatchObject({
      status: "cancelled",
      error: "Cette tâche a été interrompue à la fermeture d’Alfred. Reprenez-la explicitement pour continuer.",
    });
    expect(conversation("c1").lastStatus).toBe("cancelled");
  });

  it("garde le dernier plan de l’agent, l’enregistre et le relit, sans ligne d’outil dans le relevé", async () => {
    const id = start({ provider: "claude" });
    await useAgents.getState().send(id, message("Ajoute une page Factures"));
    const live = sessions[0];
    live.emit({ type: "status", status: "responding" });
    live.emit({
      type: "plan",
      steps: [
        { text: "Lire le guide", status: "inProgress" },
        { text: "Créer la page", status: "pending" },
      ],
    });
    live.emit({
      type: "plan",
      steps: [
        { text: "Lire le guide", status: "completed" },
        { text: "Créer la page", status: "inProgress" },
      ],
    });
    flushAgentUpdates();
    expect(conversation(id).plan).toEqual([
      { text: "Lire le guide", status: "completed" },
      { text: "Créer la page", status: "inProgress" },
    ]);
    expect(lastTurn(id).items).toEqual([]);
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));

    await vi.waitFor(() => expect(savedStatus()).toBe("done"));
    const saved = called("conversations.save").at(-1)?.conversation as Record<string, unknown>;
    expect(saved.plan).toEqual(conversation(id).plan);
    resetAgentEngine();
    useAgents.setState({ loaded: {}, headers: [] });
    native.invoke.mockImplementation(async (command: string) => (command === "conversations.get" ? saved : null));
    await useAgents.getState().ensureLoaded(id);
    expect(conversation(id).plan).toEqual([
      { text: "Lire le guide", status: "completed" },
      { text: "Créer la page", status: "inProgress" },
    ]);
  });

  it("un plan posé pendant la réponse se suit au-dessus de la saisie ; un nouveau message l’en retire jusqu’au plan suivant", async () => {
    const id = start({ provider: "claude" });
    await useAgents.getState().send(id, message("Ajoute une page Factures"));
    const live = sessions[0]!;
    live.emit({ type: "status", status: "responding" });
    expect(useAgents.getState().runtime[id]?.planLive).toBeFalsy();
    live.emit({ type: "plan", steps: [{ text: "Lire le guide", status: "inProgress" }] });
    flushAgentUpdates();
    expect(useAgents.getState().runtime[id]?.planLive).toBe(true);
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await useAgents.getState().send(id, message("Et la page Clients"));
    expect(useAgents.getState().runtime[id]?.planLive).toBe(false);
    expect(conversation(id).plan).toEqual([{ text: "Lire le guide", status: "inProgress" }]);
  });

  it("suit les tâches de l’agent hors du relevé, les arrête une par une, et les dit arrêtées à la fermeture", async () => {
    const id = start({ provider: "claude" });
    await useAgents.getState().send(id, message("Lance le serveur"));
    const live = sessions[0]!;
    const server = {
      taskId: "b1",
      kind: "command" as const,
      title: "npm run dev",
      background: true,
      status: "running" as const,
      startedAt: 1_000,
      stoppable: true,
    };
    live.emit({ type: "status", status: "responding" });
    live.emit({ type: "task", ...server });
    live.emit({ type: "task", ...server, taskId: "a1", kind: "agent", title: "Relire" });
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    // Une tâche de fond survit au tour ; elle n’est pas une ligne du relevé.
    expect(Object.keys(runtime(id)?.tasks ?? {})).toEqual(["b1", "a1"]);
    // L’outil d’un sous-agent va dans sa tâche, mis à jour en place, et jamais dans le fil.
    const tool = { itemId: "t1", kind: "command" as const, title: "Commande", detail: "cat a.txt" };
    live.emit({ type: "taskActivity", taskId: "a1", activity: { ...tool, status: "running" } });
    live.emit({
      type: "taskActivity",
      taskId: "a1",
      activity: { ...tool, detail: undefined, content: "ok", status: "completed" },
    });
    expect(runtime(id)?.courses?.a1?.items).toEqual([
      { ...tool, type: "activity", actions: undefined, content: "ok", status: "completed" },
    ]);
    // Son texte, arrivé par morceaux, se range à sa place parmi ses outils, puis le texte entier le remplace.
    live.emit({ type: "taskText", taskId: "a1", itemId: "x1", content: "J’ai " });
    live.emit({ type: "taskText", taskId: "a1", itemId: "x1", content: "lu." });
    const texts = () =>
      runtime(id)?.courses?.a1?.items.map((item) => (item.type === "text" ? item.content : item.itemId));
    await vi.waitFor(() => expect(texts()).toEqual(["t1", "J’ai lu."]));
    live.emit({ type: "taskText", taskId: "a1", itemId: "x1", content: "J’ai tout lu.", replace: true });
    expect(texts()).toEqual(["t1", "J’ai tout lu."]);
    expect(lastTurn(id).items).toEqual([]);
    live.emit({
      type: "task",
      ...server,
      taskId: "a1",
      kind: "agent",
      title: "Relire",
      status: "completed",
      endedAt: 2_000,
    });
    expect(runtime(id)?.tasks?.a1?.status).toBe("completed");

    await useAgents.getState().stopTask(id, "b1");
    expect(live.session.stopTask).toHaveBeenCalledWith("b1");

    // Le CLI fermé (interruption, erreur), ses tâches meurent avec lui.
    await useAgents.getState().cancel(id);
    expect(runtime(id)?.tasks?.b1).toMatchObject({ status: "stopped", endedAt: expect.any(Number) });
    expect(runtime(id)?.tasks?.a1?.status).toBe("completed");
    await expect(useAgents.getState().stopTask(id, "b1")).rejects.toThrow("arrêter une tâche seule");
  });

  it("oublie un plan enregistré illisible sans refuser la conversation", async () => {
    const saved = {
      id: "c3",
      title: "Plan",
      provider: "claude",
      cwd: "/espace",
      autonomy: "ask",
      createdAt: 1,
      updatedAt: 2,
      archived: false,
      unread: false,
      started: true,
      plan: [{ text: "Étape", status: "abandonnée" }],
      turns: [],
    };
    native.invoke.mockImplementation(async (command: string) => (command === "conversations.get" ? saved : null));
    await useAgents.getState().ensureLoaded("c3");
    expect(conversation("c3")).toBeDefined();
    expect(conversation("c3").plan).toBeUndefined();
  });

  it("n’ouvre pas une conversation enregistrée mal formée", async () => {
    native.invoke.mockImplementation(async (command: string) =>
      command === "conversations.get" ? { id: "c2", title: "X", turns: "rien" } : null,
    );
    await useAgents.getState().ensureLoaded("c2");
    expect(useAgents.getState().loaded.c2).toBeUndefined();
    expect(useAgents.getState().loadError).toMatch(/invalide/);
  });

  it("au démarrage, rouvre le fil de l’agent affiché, jamais une conversation de son historique (AP-17)", async () => {
    const header = (id: string, createdAt: number, extra: Record<string, unknown> = {}) => ({
      id,
      title: id,
      provider: "codex",
      cwd: "/espace",
      autonomy: "ask",
      createdAt,
      updatedAt: createdAt,
      archived: false,
      unread: false,
      started: true,
      ...extra,
    });
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "conversations.list")
        return [
          header("ancienne", 1),
          header("recente", 5),
          header("veille-fil", 2, { agent: "veille", thread: true }),
          header("veille-relances", 9, { agent: "veille", title: "Veille · Relances" }),
        ];
      if (command === "conversations.get") {
        const id = String(args?.id);
        return {
          ...header(id, 1, id.startsWith("veille") ? { agent: "veille", thread: id === "veille-fil" } : {}),
          turns: [],
        };
      }
      return null;
    });
    sessionStorage.removeItem("alfred.agents.selected");
    await useAgents.getState().load();
    // Le fil d’Alfred, adopté : sa conversation la plus récemment active.
    expect(useAgents.getState().activeId).toBe("recente");

    // Un ancien échange d’Alfred était affiché : au démarrage suivant, son fil, pas l’échange.
    await useAgents.getState().open("ancienne");
    useAgents.setState({ activeId: null });
    await useAgents.getState().load();
    expect(useAgents.getState().activeId).toBe("recente");

    // Un ancien échange de Veille (« Veille · Relances ») : le fil de Veille.
    await useAgents.getState().open("veille-relances");
    useAgents.setState({ activeId: null });
    await useAgents.getState().load();
    expect(useAgents.getState().activeId).toBe("veille-fil");
  });

  it("oublie les conversations de l’espace quitté quand un autre espace s’ouvre", async () => {
    const header = (id: string, cwd: string) => ({
      id,
      title: id,
      provider: "codex",
      cwd,
      autonomy: "ask",
      createdAt: 1,
      updatedAt: 1,
      archived: false,
      unread: false,
      started: true,
    });
    let space = "/espace";
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "conversations.list")
        return space === "/espace" ? [header("ici", space)] : [header("la-bas", space)];
      if (command === "conversations.get") return { ...header(String(args?.id), space), turns: [] };
      return null;
    });
    sessionStorage.removeItem("alfred.agents.selected");
    await useAgents.getState().load();
    expect(useAgents.getState().activeId).toBe("ici");
    // Une conversation neuve, pas encore enregistrée, reste à l’espace où elle est née.
    useAgents.getState().create();

    space = "/autre";
    useShell.setState({ snapshot: { path: "/autre", name: "Autre" } as unknown as Snapshot });
    await useAgents.getState().load();
    expect(useAgents.getState().headers.map((conversation) => conversation.id)).toEqual(["la-bas"]);
    expect(Object.keys(useAgents.getState().loaded)).toEqual(["la-bas"]);
    expect(useAgents.getState().activeId).toBe("la-bas");
  });
});

describe("lot 3 · sessions", () => {
  it("rattrape une reprise refusée par une session neuve qui rejoue l’historique", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "thr_1" });
    useAgents.getState().update(id, { model: "gpt-5-mini" });
    const realCreate = vi.mocked(createSession).getMockImplementation()!;
    vi.mocked(createSession).mockImplementationOnce(async () => {
      throw new Error("thread introuvable");
    });
    await useAgents.getState().send(id, message("Deux"));
    expect(vi.mocked(createSession).mock.calls.at(-2)?.[0].resumeSessionId).toBe("thr_1");
    const fresh = sessions.at(-1)!;
    expect(fresh.options.resumeSessionId).toBeUndefined();
    expect(fresh.options.history).toContain("Réponse un.");
    expect(fresh.session.send).toHaveBeenCalledWith("Deux", [], lastTurn(id).id);
    expect(conversation(id).sessionId).toBeUndefined();
    vi.mocked(createSession).mockImplementation(realCreate);
  });

  it("Claude Code qui refuse la reprise au premier message : session neuve et même message renvoyé", async () => {
    const id = start({ provider: "claude", model: "opus" });
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "sess_1" });
    useAgents.getState().update(id, { model: "sonnet" });
    await useAgents.getState().send(id, message("Deux"));
    const resumed = sessions.at(-1)!;
    expect(resumed.options.resumeSessionId).toBe("sess_1");
    resumed.emit({ type: "error", message: "Claude Code s’est arrêté : No conversation found with session ID" });
    resumed.emit({ type: "status", status: "closed" });
    await vi.waitFor(() => expect(sessions).toHaveLength(3));
    const fresh = sessions[2];
    expect(fresh.options.resumeSessionId).toBeUndefined();
    expect(fresh.options.history).toContain("Réponse un.");
    await vi.waitFor(() => expect(fresh.session.send).toHaveBeenCalledWith("Deux", [], lastTurn(id).id));
    expect(lastTurn(id)).toMatchObject({ status: "running" });
    expect(lastTurn(id).error).toBeUndefined();
  });

  const notices = (id: string) =>
    lastTurn(id).items.flatMap((item) => (item.kind === "activity" ? [[item.title, item.content]] : []));

  it("dit dans le fil qu’une reprise refusée a ouvert une session neuve, sans le redire au modèle", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "thr_1" });
    useAgents.getState().update(id, { model: "gpt-5-mini" });
    vi.mocked(createSession).mockRejectedValueOnce(new Error("thread introuvable"));
    await useAgents.getState().send(id, message("Deux"));
    expect(notices(id)).toEqual([["Reprise impossible", expect.stringContaining("thread introuvable")]]);
    expect(lastTurn(id)).toMatchObject({ status: "running", delivery: "sending" });
    expect(sessions.at(-1)!.session.send).toHaveBeenCalledWith("Deux", [], lastTurn(id).id);
    sessions.at(-1)!.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    const { id: forkId } = await useAgents.getState().fork(id, lastTurn(id).id);
    await useAgents.getState().send(forkId, message("Trois"));
    expect(sessions.at(-1)!.options.history).toContain('"content":"Deux"');
    expect(sessions.at(-1)!.options.history).not.toContain("Reprise impossible");
    expect(notices(forkId)).toEqual([]);
  });

  it("Claude Code : la reprise refusée au premier message se dit aussi dans le fil", async () => {
    const id = start({ provider: "claude", model: "opus" });
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "sess_1" });
    useAgents.getState().update(id, { model: "sonnet" });
    await useAgents.getState().send(id, message("Deux"));
    sessions.at(-1)!.emit({ type: "error", message: "No conversation found with session ID" });
    sessions.at(-1)!.emit({ type: "status", status: "closed" });
    await vi.waitFor(() => expect(sessions.at(-1)!.session.send).toHaveBeenCalled());
    await vi.waitFor(() => expect(sessions).toHaveLength(3));
    expect(notices(id)).toEqual([["Reprise impossible", expect.stringContaining("No conversation found")]]);
    expect(conversation(id).sessionId).toBeUndefined();
  });

  it("garde la session du harnais quand la session neuve ne s’ouvre pas non plus", async () => {
    for (const provider of ["codex", "claude"] as const) {
      const id = start({ provider });
      const first = await answeredTurn(id, "Un", "Réponse un.");
      first.emit({ type: "session", sessionId: "s_1" });
      useAgents.getState().update(id, { effort: "high" });
      const opened = sessions.length;
      if (provider === "codex") vi.mocked(createSession).mockRejectedValueOnce(new Error("CLI occupé"));
      else {
        await useAgents.getState().send(id, message("Deux"));
        expect(sessions).toHaveLength(opened + 1);
      }
      vi.mocked(createSession).mockRejectedValueOnce(new Error("CLI absent"));
      if (provider === "codex") await useAgents.getState().send(id, message("Deux"));
      else sessions.at(-1)!.emit({ type: "status", status: "closed" });
      await vi.waitFor(() => expect(lastTurn(id)).toMatchObject({ status: "error", error: "CLI absent" }));
      expect(conversation(id).sessionId).toBe("s_1");
      expect(notices(id)).toEqual([]);
      await useAgents.getState().retry(id);
      expect(sessions.at(-1)!.options.resumeSessionId).toBe("s_1");
    }
  });

  it("une longue conversation repart : historique borné avec ses consignes, et le fil le dit", async () => {
    const id = start();
    await answeredTurn(id, "Ancien", "é".repeat(90_000));
    await answeredTurn(id, "Récent", "è".repeat(60_000));
    const expectBounded = (target: string) => {
      const { instructions, history } = sessions.at(-1)!.options;
      expect(utf8Length(instructions ?? "") + utf8Length(history ?? "")).toBeLessThanOrEqual(MAX_INSTRUCTIONS_BYTES);
      expect(history).toContain('"content":"Récent"');
      expect(history).not.toContain('"content":"Ancien"');
      expect(notices(target).at(-1)?.[0]).toBe("Historique raccourci");
    };
    // « Repartir d’ici ».
    const { id: forkId } = await useAgents.getState().fork(id, lastTurn(id).id);
    await useAgents.getState().send(forkId, message("Suite"));
    expectBounded(forkId);
    expect(notices(forkId)).toHaveLength(1);
    // Autre harnais.
    useAgents.getState().update(id, { provider: "opencode", model: "a/b" });
    await useAgents.getState().send(id, message("Suite"));
    expectBounded(id);
    // Reprise refusée : les deux informations.
    sessions.at(-1)!.emit({ type: "session", sessionId: "ses_1" });
    sessions.at(-1)!.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    useAgents.getState().update(id, { effort: "high" });
    vi.mocked(createSession).mockRejectedValueOnce(new Error("introuvable"));
    await useAgents.getState().send(id, message("Encore"));
    expectBounded(id);
    expect(notices(id).map(([title]) => title)).toEqual(["Reprise impossible", "Historique raccourci"]);
  });

  it("libère le CLI d’une conversation au repos depuis 10 min, puis le rouvre au message suivant", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "thr_1" });
    expect(await releaseIdleAgentSessions(10 * 60_000, Date.now() + 60_000)).toBe(0);
    expect(await releaseIdleAgentSessions(10 * 60_000, Date.now() + 10 * 60_000)).toBe(1);
    expect(first.session.close).toHaveBeenCalled();
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions).toHaveLength(2);
    expect(sessions[1].options.resumeSessionId).toBe("thr_1");
  });

  it("la réponse du harnais à un sous-agent qui finit après le tour a son propre tour (AP-87)", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Lancé.");
    // Sans sous-agent, un reste d’une réponse finie n’ouvre rien.
    first.emit({ type: "message", itemId: "reste", content: "Reste." });
    flushAgentUpdates();
    expect(useAgents.getState().loaded[id].turns).toHaveLength(1);
    const task = { type: "task", taskId: "a1", kind: "agent", title: "Recherche", background: true, startedAt: 1 };
    first.emit({ ...task, status: "running" } as HarnessEvent);
    first.emit({ ...task, status: "completed", endedAt: Date.now(), result: "girafe" } as HarnessEvent);
    first.emit({ type: "message", itemId: "fin", content: "Le sous-agent a trouvé : girafe." });
    flushAgentUpdates();
    const turns = useAgents.getState().loaded[id].turns;
    expect(turns).toHaveLength(2);
    // Demandé au clavier : le résultat se lit.
    expect(turns[1].user.spoken).toBeUndefined();
    expect(turns[1].id.startsWith(WORKER_TURN)).toBe(true);
    expect(turns[1].user.text).toContain("Recherche");
    expect(turns[1].items).toMatchObject([{ kind: "message", content: "Le sous-agent a trouvé : girafe." }]);
    first.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    expect(requestTurn(useAgents.getState().loaded[id].turns)?.user.text).toBe("Un");
  });

  it("un réveil annoncé par le harnais a son tour, même longtemps après la fin du sous-agent (AP-138)", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Lancé.");
    const task = { type: "task", taskId: "a1", kind: "agent", title: "Recherche", background: true, startedAt: 1 };
    first.emit({ ...task, status: "completed", endedAt: Date.now() - 10 * 60_000, result: "girafe" } as HarnessEvent);
    first.emit({ type: "status", status: "responding" });
    first.emit({ type: "message", itemId: "fin", content: "Le sous-agent a trouvé : girafe." });
    flushAgentUpdates();
    expect(lastTurn(id).id.startsWith(WORKER_TURN)).toBe(true);
    expect(lastTurn(id).items).toMatchObject([{ kind: "message", content: "Le sous-agent a trouvé : girafe." }]);
  });

  it("le résultat d’un sous-agent demandé à la voix se dit, même après une demande tapée (AP-134)", async () => {
    const id = start();
    await useAgents.getState().send(id, { ...message("Cherche l’animal"), spoken: true });
    const { emit } = sessions[0];
    const task = { type: "task", taskId: "a1", kind: "agent", title: "Recherche", background: true };
    emit({ ...task, status: "running", startedAt: Date.now() } as HarnessEvent);
    emit({ type: "message", itemId: "m1", content: "Je cherche.", replace: true });
    emit({ type: "status", status: "idle" });
    // « Je cherche » : le cœur sait que la suite viendra.
    await vi.waitFor(() => expect(called("voice.reply.speak")).toMatchObject([{ origin: "voice", working: true }]));
    await new Promise((resolve) => setTimeout(resolve, 5));
    await useAgents.getState().send(id, message("Merci"));
    emit({ type: "message", itemId: "m2", content: "Je vous en prie.", replace: true });
    emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    emit({
      ...task,
      status: "completed",
      startedAt: conversation(id).turns[0].startedAt + 1,
      endedAt: Date.now(),
    } as HarnessEvent);
    emit({ type: "message", itemId: "fin", content: "C’est une girafe." });
    flushAgentUpdates();
    expect(lastTurn(id).id.startsWith(WORKER_TURN)).toBe(true);
    expect(lastTurn(id).user.spoken).toBe(true);
  });

  it("garde la session dont un sous-agent natif travaille encore", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Lancé.");
    const task = { type: "task", taskId: "a1", kind: "agent", title: "Recherche", background: true, startedAt: 1 };
    first.emit({ ...task, status: "running" } as HarnessEvent);
    expect(await releaseIdleAgentSessions(10 * 60_000, Date.now() + 20 * 60_000)).toBe(0);
    first.emit({ ...task, status: "completed" } as HarnessEvent);
    expect(await releaseIdleAgentSessions(10 * 60_000, Date.now() + 20 * 60_000)).toBe(1);
  });

  it("donne à chaque session la consigne du bloc de question", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Bonjour"));
    expect(sessions[0].options.instructions).toContain("bloc de code de langage alfred-question");
  });
});

describe("lot 3 · flux d’une réponse", () => {
  it("borne la sortie d’une activité à 32 000 caractères en gardant la fin", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Lance"));
    sessions[0].emit({ type: "activity", itemId: "c", kind: "command", title: "Commande", status: "running" });
    sessions[0].emit({ type: "activityDelta", itemId: "c", content: `${"a".repeat(40_000)}FIN` });
    flushAgentUpdates();
    const item = lastTurn(id).items[0] as { content: string };
    expect(item.content).toHaveLength(32_000);
    expect(item.content.startsWith("[… début de la sortie omis …]\n")).toBe(true);
    expect(item.content.endsWith("FIN")).toBe(true);
  });

  it("annonce le premier fragment tout de suite et regroupe les suivants", async () => {
    vi.useFakeTimers();
    try {
      const id = start();
      await useAgents.getState().send(id, message("Bonjour"));
      const texts = () => lastTurn(id).items.map((item) => (item.kind === "message" ? item.content : ""));
      sessions[0].emit({ type: "message", itemId: "m", content: "Bon" });
      expect(texts()).toEqual(["Bon"]);
      sessions[0].emit({ type: "message", itemId: "m", content: "jour" });
      sessions[0].emit({ type: "message", itemId: "m", content: " !" });
      expect(texts()).toEqual(["Bon"]);
      vi.advanceTimersByTime(120);
      expect(texts()).toEqual(["Bonjour !"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("arrête un tour muet depuis 3 min au milieu de sa réponse", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Bonjour"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].emit({ type: "message", itemId: "m", content: "Je commence" });
    const now = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(now + 2 * 60_000);
    try {
      checkAgentSilence();
      expect(lastTurn(id).status).toBe("running");
      clock.mockReturnValue(now + 4 * 60_000);
      checkAgentSilence();
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
      expect(lastTurn(id).error).toBe(
        "Le CLI ne donne plus signe de vie depuis 4 min au milieu de sa réponse. Le tour a été arrêté ; relancez la tâche.",
      );
      expect(sessions[0].session.close).toHaveBeenCalled();
    } finally {
      clock.mockRestore();
    }
  });

  it("laisse travailler sans limite une commande en cours", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Compile"));
    sessions[0].emit({ type: "activity", itemId: "c", kind: "command", title: "Commande", status: "running" });
    const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60 * 60_000);
    try {
      checkAgentSilence();
      expect(lastTurn(id).status).toBe("running");
    } finally {
      clock.mockRestore();
    }
  });
});

describe("lot 3 · titres, archives, notifications", () => {
  it("limite le titre à 80 caractères et retire le nommage automatique au renommage", async () => {
    const id = start();
    await useAgents
      .getState()
      .send(id, message(`Une demande dont la première ligne est bien trop longue pour un titre ${"x".repeat(40)}`));
    expect(conversation(id).title.endsWith("…")).toBe(true);
    expect(conversation(id).autoTitle).toBe(true);
    await useAgents.getState().rename(id, "y".repeat(120));
    expect(conversation(id).title).toHaveLength(80);
    expect(conversation(id).autoTitle).toBeUndefined();
  });

  it("ne confie pas au nommage un titre déjà parlant", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Page Factures"));
    expect(conversation(id).autoTitle).toBeUndefined();
  });

  it("note la date d’archivage et l’efface à la restauration", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    useAgents.getState().update(id, { unread: true });
    await useAgents.getState().archive(id);
    expect(conversation(id)).toMatchObject({ archived: true, unread: false, archivedAt: expect.any(Number) });
    await useAgents.getState().unarchive(id);
    expect(conversation(id).archived).toBe(false);
    expect("archivedAt" in conversation(id)).toBe(false);
  });

  it("une notification par tour, avec « Ouvrir » qui affiche la conversation", async () => {
    const { useNotifications } = await import("../../shell/notifications");
    useNotifications.setState({ items: [], toasts: [] });
    const id = start();
    useShell.setState({ view: { kind: "settings" } });
    await useAgents.getState().send(id, message("Bonjour"));
    sessions[0].emit({ type: "message", itemId: "m", content: "Fait.", replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    sessions[0].emit({ type: "status", status: "closed" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await new Promise((resolve) => setTimeout(resolve, 0));
    const items = useNotifications.getState().items;
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ tone: "success", action: { label: "Ouvrir" } });
    items[0].action!.run();
    await vi.waitFor(() => expect(useShell.getState().view).toEqual({ kind: "agent" }));
    expect(useAgents.getState().activeId).toBe(id);
  });

  it("une demande d’accord reste affichée, avec « Répondre »", async () => {
    const { useNotifications } = await import("../../shell/notifications");
    useNotifications.setState({ items: [], toasts: [] });
    vi.useFakeTimers();
    try {
      const id = start();
      useShell.setState({ view: { kind: "settings" } });
      await useAgents.getState().send(id, message("Nettoie"));
      const request = { id: "a1", title: "Supprimer dist", options: [] };
      sessions[0].emit({ type: "approval", request });
      sessions[0].emit({ type: "approval", request: { ...request, id: "a2" } });
      expect(useNotifications.getState().items).toHaveLength(1);
      expect(useNotifications.getState().items[0]).toMatchObject({ tone: "warning", action: { label: "Répondre" } });
      vi.advanceTimersByTime(10_000);
      expect(useNotifications.getState().toasts).toHaveLength(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("ne notifie pas une conversation ouverte dans le panneau d’agent de la page affichée", async () => {
    const { useNotifications } = await import("../../shell/notifications");
    useNotifications.setState({ items: [], toasts: [] });
    const id = start();
    useShell.setState({
      view: { kind: "section", id: "notes/main" },
      activeTab: { "notes/main": "notes/page" },
      agentPanel: { "notes/page": id },
      panelHidden: {},
    });
    await answeredTurn(id, "Un", "Réponse un.");
    expect(useNotifications.getState().items).toEqual([]);
  });

  it("un tour arrêté non lu est annoncé comme un échec", async () => {
    const { useNotifications } = await import("../../shell/notifications");
    useNotifications.setState({ items: [], toasts: [] });
    const id = start();
    useShell.setState({ view: { kind: "settings" } });
    await useAgents.getState().send(id, message("Long travail"));
    sessions[0].session.cancel.mockImplementation(async () => sessions[0].emit({ type: "status", status: "idle" }));
    await useAgents.getState().cancel(id);
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("cancelled"));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(useNotifications.getState().items[0]).toMatchObject({
      tone: "error",
      title: "Long travail : je me suis arrêté",
      dedupeKey: expect.stringMatching(/^agent-error:/),
    });
  });
});

describe("passe moteur · comportements de OneApp", () => {
  it("un envoi refusé par le CLI termine le tour en erreur et ferme la session", async () => {
    const id = start();
    vi.mocked(createSession).mockImplementationOnce(async (options) => {
      const fake = {
        send: vi.fn(async () => {
          throw new Error("Codex prépare déjà une réponse.");
        }),
        answer: vi.fn(),
        cancel: vi.fn(async () => undefined),
        close: vi.fn(async () => undefined),
      };
      sessions.push({ options, emit: options.onEvent, session: fake as unknown as FakeSession["session"] });
      return fake as unknown as HarnessSession;
    });
    await useAgents.getState().send(id, message("Bonjour"));
    expect(lastTurn(id)).toMatchObject({ status: "error", error: "Codex prépare déjà une réponse." });
    expect(sessions[0].session.close).toHaveBeenCalled();
    await useAgents.getState().send(id, message("Encore"));
    expect(sessions).toHaveLength(2);
  });

  it("après une erreur, la file part dans l’ordre : l’ancien message d’abord, le nouveau à son tour", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    sessions[0].emit({ type: "error", message: "Le modèle a échoué." });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    await useAgents.getState().send(id, message("Trois"));
    expect(lastTurn(id).user.text).toBe("Deux");
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Trois"]);
    const live = sessions.at(-1)!;
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).user.text).toBe("Trois"));
  });

  it("« Relancer l’exécution » reprend le message du tour, avant la file, dans un tour qui lui est rattaché", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    sessions[0].emit({ type: "error", message: "Le modèle a échoué." });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("error"));
    const failed = lastTurn(id);
    await useAgents.getState().retry(id);
    expect(lastTurn(id)).toMatchObject({ status: "running", retryOf: failed.id, user: { text: "Un" } });
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Deux"]);
    // L’historique rejoué ne cite le message qu’une fois.
    expect(sessions.at(-1)!.options.history?.match(/"content":"Un"/g)).toHaveLength(1);
  });

  it("Codex : un message avec fichier, collage et référence se glisse dans la réponse, une seule fois", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    const file = { path: "/a.png", name: "a.png" };
    const full: UserMessage = {
      text: "Regarde",
      attachments: [file],
      contexts: [{ id: "p", title: "Texte collé 1", text: "collage" }],
      references: [{ kind: "file", name: "b.ts", path: "/w/b.ts" }],
    };
    await useAgents.getState().send(id, full, { now: true });
    expect(sessions[0].session.cancel).not.toHaveBeenCalled();
    expect(sessions[0].session.send).toHaveBeenCalledTimes(1);
    expect(sessions[0].session.steer).toHaveBeenCalledTimes(1);
    const [text, files, clientId] = sessions[0].session.steer.mock.calls[0];
    expect(text).toBe(outgoingText(full));
    // Le fichier joint part à côté du texte, qui ne le cite pas en double.
    expect(text).not.toContain("/a.png");
    expect(files).toEqual([file]);
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Regarde"]);
    expect(lastTurn(id)).toMatchObject({ id: clientId, status: "running", user: full });
    expect(runtime(id).queued).toEqual([]);
  });

  it("après une orientation, la suite d’une activité commencée reste dans son tour", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "status", status: "responding" });
    sessions[0].emit({ type: "activity", itemId: "cmd", kind: "command", title: "Commande", status: "running" });
    await useAgents.getState().send(id, message("Plutôt ceci"), { now: true });
    sessions[0].emit({ type: "activity", itemId: "cmd", kind: "command", title: "Commande", status: "completed" });
    sessions[0].emit({ type: "message", itemId: "m2", content: "Entendu.", replace: true });
    flushAgentUpdates();
    const [first, second] = conversation(id).turns;
    expect(first.items).toEqual([expect.objectContaining({ id: "cmd", status: "completed" })]);
    expect(second.items).toEqual([expect.objectContaining({ id: "m2", content: "Entendu." })]);
  });

  it("ignore ce qui arrive hors d’un tour en cours", async () => {
    const id = start();
    const live = await answeredTurn(id, "Un", "Réponse un.");
    live.emit({ type: "message", itemId: "tard", content: "En retard." });
    flushAgentUpdates();
    expect(lastTurn(id).items.map((item) => item.id)).toEqual(["m-Un"]);
  });

  it("clôt les activités restées ouvertes à la fin du tour : réflexion terminée, outil arrêté", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    const live = sessions[0];
    live.emit({ type: "activity", itemId: "r", kind: "analysis", title: "Analyse", status: "running" });
    live.emit({ type: "activity", itemId: "c", kind: "command", title: "Commande", status: "running" });
    live.emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    expect(lastTurn(id).items.map((item) => item.kind === "activity" && item.status)).toEqual([
      "completed",
      "cancelled",
    ]);

    await useAgents.getState().send(id, message("Deux"));
    const next = sessions.at(-1)!;
    next.emit({ type: "activity", itemId: "r2", kind: "analysis", title: "Analyse", status: "running" });
    await useAgents.getState().cancel(id);
    expect(lastTurn(id).items.map((item) => item.kind === "activity" && item.status)).toEqual(["cancelled"]);
  });

  it("garde la réflexion quand le CLI la termine par un résumé vide", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    sessions[0].emit({ type: "activityDelta", itemId: "r", content: "Je réfléchis." });
    sessions[0].emit({
      type: "activity",
      itemId: "r",
      kind: "analysis",
      title: "Analyse",
      content: "",
      status: "completed",
    });
    flushAgentUpdates();
    expect(lastTurn(id).items[0]).toMatchObject({ content: "Je réfléchis.", status: "completed" });
  });

  it("une réponse terminée par une question attend l’utilisateur et l’annonce comme telle", async () => {
    const { useNotifications } = await import("../../shell/notifications");
    useNotifications.setState({ items: [], toasts: [] });
    const id = start();
    useShell.setState({ view: { kind: "settings" } });
    await useAgents.getState().send(id, message("Prépare la page"));
    const reply = 'Deux choix.\n\n```alfred-question\n{"question":"Quelle couleur ?","options":["Bleu","Vert"]}\n```';
    sessions[0].emit({ type: "message", itemId: "m", content: reply, replace: true });
    sessions[0].emit({ type: "status", status: "idle" });
    await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(conversation(id).pendingQuestion).toBe("Quelle couleur ?");
    expect(useNotifications.getState().items[0]).toMatchObject({
      tone: "warning",
      title: "Prépare la page : j’attends votre réponse",
      description: "Quelle couleur ?",
      action: { label: "Répondre" },
    });
    await useAgents.getState().send(id, message("Bleu"));
    expect(conversation(id).pendingQuestion).toBeUndefined();
  });

  it("archiver une conversation au travail l’arrête sans l’annoncer et garde sa file", async () => {
    const { useNotifications } = await import("../../shell/notifications");
    useNotifications.setState({ items: [], toasts: [] });
    const id = start();
    useShell.setState({ view: { kind: "settings" } });
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    await useAgents.getState().archive(id);
    expect(lastTurn(id).status).toBe("cancelled");
    expect(runtime(id).queued.map((item) => item.message.text)).toEqual(["Deux"]);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(useNotifications.getState().items).toEqual([]);
  });

  it("enregistre la file et la rend à l’ouverture de la conversation", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Un"));
    await useAgents.getState().send(id, message("Deux"));
    await useAgents.getState().flush();
    const saved = called("conversations.save").at(-1)?.conversation as Record<string, unknown>;
    expect(saved.queued).toEqual([expect.objectContaining({ message: expect.objectContaining({ text: "Deux" }) })]);

    native.invoke.mockImplementation(async (command: string) =>
      command === "conversations.get" ? { ...saved, id: "relue" } : null,
    );
    await useAgents.getState().ensureLoaded("relue");
    expect(runtime("relue").queued.map((item) => item.message.text)).toEqual(["Deux"]);
    expect("queued" in conversation("relue")).toBe(false);
  });

  it("changer de harnais oublie la session de l’ancien : la suivante rejoue l’historique", async () => {
    const id = start({ provider: "claude" });
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "sess_1" });
    useAgents.getState().update(id, { provider: "codex" });
    expect(conversation(id).sessionId).toBeUndefined();
    useAgents.getState().update(id, { model: "gpt-5" });
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions.at(-1)!.options.resumeSessionId).toBeUndefined();
  });

  it("confie au nommage une deuxième reprise du même fil, dont le titre est déjà porté", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    const turnId = lastTurn(id).id;
    const first = await useAgents.getState().fork(id, turnId);
    expect(conversation(first.id).autoTitle).toBeUndefined();
    const second = await useAgents.getState().fork(id, turnId);
    expect(conversation(second.id).autoTitle).toBe(true);
  });

  it("Codex reçoit la consigne de ses outils de fichiers, l’historique rejoué à part", async () => {
    const id = start();
    await answeredTurn(id, "Un", "Réponse un.");
    useAgents.getState().update(id, { model: "gpt-5-mini" });
    await useAgents.getState().send(id, message("Deux"));
    const { instructions, history } = sessions.at(-1)!.options;
    expect(instructions).toContain("apply_patch");
    expect(instructions).not.toContain("Historique de reprise");
    expect(history).toContain("Historique de reprise");
  });

  it("OpenCode : pièce jointe, skill cité, lendemain et reprise ne changent pas un mot des consignes", async () => {
    vi.useFakeTimers({ toFake: ["Date"], now: new Date(2026, 11, 16, 12) });
    try {
      const origin = start({ provider: "opencode", model: "fournisseur/modele" });
      await answeredTurn(origin, "Un", "Réponse un.");
      // Session neuve qui rejoue l’historique, puis reprise de cette même session.
      const { id } = await useAgents.getState().fork(origin, lastTurn(origin).id);
      const opened = sessions.length;
      const first = await answeredTurn(id, "Deux", "Réponse deux.");
      first.emit({ type: "session", sessionId: "ses_1" });
      expect(first.options.history).toContain("Réponse un.");
      expect(first.options.instructions).toContain("réutilise un guide, un skill ou un fichier déjà lu");
      const skill = { kind: "skill" as const, name: "revue", path: "/skills/revue/SKILL.md", id: "r1", offset: 0 };
      await useAgents.getState().send(id, { ...message("Trois"), references: [skill] });
      expect(sessions).toHaveLength(opened + 1);
      expect(vi.mocked(first.session.send).mock.calls.at(-1)?.[0]).toContain("Utilise le skill $revue.");
      first.emit({ type: "status", status: "idle" });
      await vi.waitFor(() => expect(lastTurn(id).status).toBe("done"));

      vi.setSystemTime(new Date(2026, 11, 17, 12));
      await useAgents.getState().update(id, { effort: "high" });
      await useAgents.getState().send(id, message("Quatre"));
      const resumed = sessions.at(-1)!;
      expect(resumed.options.resumeSessionId).toBe("ses_1");
      expect(resumed.options.instructions).toBe(first.options.instructions);
      expect(resumed.options.history).toBeUndefined();
    } finally {
      vi.useRealTimers();
    }
  });

  it("une erreur du CLI au repos ferme aussi la session", async () => {
    const id = start();
    const live = await answeredTurn(id, "Un", "Réponse un.");
    live.emit({ type: "error", message: "OpenCode s’est arrêté." });
    await vi.waitFor(() => expect(live.session.close).toHaveBeenCalled());
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions).toHaveLength(2);
  });

  it("la surveillance du silence attend que le CLI soit lancé", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Bonjour"));
    useAgents.setState((state) => ({ runtime: { ...state.runtime, [id]: { ...runtime(id), status: "connecting" } } }));
    vi.useFakeTimers();
    try {
      vi.setSystemTime(Date.now() + 60 * 60_000);
      checkAgentSilence();
      expect(lastTurn(id).status).toBe("running");
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("plan d’Alfred", () => {
  it("retire la ligne d’un outil annoncé sans commande quand la commande se révèle `alfred plan`", async () => {
    const id = start();
    await useAgents.getState().send(id, message("Corrige la page"));
    const live = sessions.at(-1)!;
    live.emit({ type: "activity", itemId: "p1", kind: "command", title: "Commande", status: "running" });
    expect(lastTurn(id).items.some((item) => item.id === "p1")).toBe(true);
    live.emit({
      type: "activity",
      itemId: "p1",
      kind: "command",
      title: "Commande",
      detail: 'alfred plan "Examiner" --current 1',
      status: "running",
    });
    flushAgentUpdates();
    expect(lastTurn(id).items.some((item) => item.id === "p1")).toBe(false);
  });

  it("reconnaît un appel à `alfred plan`, pour ne montrer que le plan", () => {
    for (const command of [
      'alfred plan "Examiner" --current 2',
      "sh -lc 'alfred plan --done'",
      "powershell -NoProfile -Command \"alfred plan 'A' --current 1\"",
      "/Users/x/Library/Application Support/bin/alfred plan --done",
      "cmd /c alfred.exe plan --done",
    ])
      expect(isPlanCall("Commande", command), command).toBe(true);
    for (const command of ["alfred check", "alfred planifier", "sh -lc 'ls; alfred plan --done'"])
      expect(isPlanCall("Commande", command), command).toBe(false);
    expect(isPlanCall("alfred_plan", undefined)).toBe(true);
  });
});

describe("fil d’un agent · sessions (AP-15)", () => {
  const HOUR = 3_600_000;
  const notices = (id: string) =>
    lastTurn(id).items.flatMap((item) => (item.kind === "activity" ? [[item.title, item.content]] : []));
  /** Recule tous les tours de la conversation de `hours` heures, comme un fil laissé de côté. */
  const age = (id: string, hours: number) =>
    useAgents.setState((state) => ({
      loaded: {
        ...state.loaded,
        [id]: {
          ...conversation(id),
          turns: conversation(id).turns.map((turn) => ({
            ...turn,
            startedAt: turn.startedAt - hours * HOUR,
            endedAt: (turn.endedAt ?? turn.startedAt) - hours * HOUR,
          })),
        },
      },
    }));
  /** Le cœur rend des résumés et de la mémoire pour la reprise ; `brief` remplace sa réponse. */
  const withBrief = (brief: () => Promise<unknown>) => {
    const base = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "roster.session.brief") {
        commands.push([command, args]);
        return brief();
      }
      return base(command, args);
    });
  };
  const brief = { summaries: "## 2026-12-19 — Factures\n\nRelances faites.", memory: "- Réponses courtes." };

  it("moins de 6 h après le dernier échange, le fil reprend sa session ; aucune consigne de reprise", async () => {
    const id = start({ thread: true });
    const first = await answeredTurn(id, "Un", "Réponse un.");
    expect(first.options.instructions).toContain("fresh_start");
    age(id, 5);
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions).toHaveLength(1);
    expect(first.session.send).toHaveBeenLastCalledWith("Deux", [], lastTurn(id).id);
    expect(notices(id)).toEqual([]);
    expect(called("roster.session.close")).toEqual([]);
  });

  it("Alfred reçoit le résultat d’une automatisation, sans que son fil ait été ouvert (AP-56)", async () => {
    const id = start({ thread: true });
    await answeredTurn(id, "Un", "Réponse un.");
    const base = native.invoke.getMockImplementation()!;
    const text = `Paul attend une réponse\n\n${"détail ".repeat(100)}fin.`;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
      command === "roster.traces"
        ? [
            {
              id: "t1",
              at: Date.now() + 1,
              kind: "information",
              from: "mails",
              fromName: "Mails",
              to: "alfred",
              toName: "Alfred",
              text,
            },
          ]
        : base(command, args),
    );
    // Le résultat est arrivé pendant que l’utilisateur ne regardait rien.
    await tracesStore.refresh();
    await useAgents.getState().send(id, message("Réponds-lui"));
    const sent = String(sessions[0]!.session.send.mock.calls.at(-1)?.[0]);
    expect(sent).toContain("- Mails : Paul attend une réponse");
    expect(sent).toContain("fin.");
  });

  it("péremption : une session neuve reçoit résumés, mémoire et derniers messages ; le relevé va au carnet ; un repère dans le fil", async () => {
    withBrief(async () => brief);
    const id = start({ thread: true });
    const first = await answeredTurn(id, "Un", "Réponse un.");
    first.emit({ type: "session", sessionId: "thr_1" });
    age(id, 7);
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions).toHaveLength(2);
    expect(first.session.close).toHaveBeenCalled();
    const fresh = sessions[1]!;
    expect(fresh.options.resumeSessionId).toBeUndefined();
    expect(fresh.options.history).toContain("le dernier échange est ancien");
    expect(fresh.options.history).toContain("Relances faites.");
    expect(fresh.options.history).toContain("Réponses courtes.");
    expect(fresh.options.history).toContain("Réponse un.");
    expect(fresh.session.send).toHaveBeenCalledWith("Deux", [], lastTurn(id).id);
    expect(lastTurn(id)).toMatchObject({ status: "running" });
    expect(called("roster.session.brief")).toEqual([{ conversation: id, request: "Deux" }]);
    expect(called("roster.session.close")).toEqual([
      { conversation: id, reason: "Session périmée", digest: "- Un → Réponse un." },
    ]);
    // Le repère discret dans le fil : la date du dernier échange ; le fil reste entier.
    expect(notices(id)).toEqual([["Nouvelle session", expect.stringContaining("Dernier échange le ")]]);
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Un", "Deux"]);
    expect(conversation(id).session).toMatchObject({ turn: lastTurn(id).id, reason: "stale" });
    expect(conversation(id).sessionId).toBeUndefined();
  });

  it("fresh_start : la demande suivante part dans une session neuve avec le sujet ; le résumé de l’agent suffit", async () => {
    withBrief(async () => brief);
    const id = start({ thread: true });
    await answeredTurn(id, "Un", "Réponse un.");
    useAgents.getState().update(id, { freshStart: { reason: "Voyage à Lyon", at: Date.now(), summarized: true } });
    await useAgents.getState().send(id, message("Réserve un train"));
    expect(sessions).toHaveLength(2);
    expect(sessions[1]!.options.history).toContain("Sujet : Voyage à Lyon.");
    expect(notices(id)).toEqual([["Nouvelle session", expect.stringContaining("Voyage à Lyon")]]);
    // L’agent a écrit son résumé dans le carnet : pas de second relevé.
    expect(called("roster.session.close")).toEqual([]);
    expect(conversation(id).freshStart).toBeUndefined();
    expect(conversation(id).session).toMatchObject({ reason: "fresh", topic: "Voyage à Lyon" });
  });

  it("contexte trop long : session neuve sans l’ancienne conversation entière, relevé borné aux derniers échanges", async () => {
    withBrief(async () => brief);
    const id = start({ thread: true });
    const at = Date.now() - HOUR;
    const old = Array.from({ length: 40 }, (_, index) => ({
      id: `ancien-${index}`,
      user: message(`Ancien ${index}`),
      items: [{ kind: "message" as const, id: `r-${index}`, content: `Réponse ${index}` }],
      status: "done" as const,
      startedAt: at,
      endedAt: at,
    }));
    useAgents.setState((state) => ({
      loaded: { ...state.loaded, [id]: { ...conversation(id), started: true, turns: old } },
    }));
    await useAgents.getState().send(id, message("Suite"));
    const history = sessions.at(-1)!.options.history ?? "";
    expect(history).toContain("trop longue");
    expect(history).toContain("Ancien 39");
    expect(history).toContain("Ancien 36");
    expect(history).not.toContain("Ancien 35");
    expect(history).not.toContain('Ancien 0"');
    const [closed] = called("roster.session.close") as Array<{ digest: string; reason: string }>;
    expect(closed?.reason).toBe("Session trop longue");
    expect(closed?.digest).toContain("Ancien 39");
    expect(closed?.digest).not.toContain("Ancien 27 ");
    expect(closed?.digest.split("\n")).toHaveLength(12);
  });

  it("un cœur en panne à la reprise ne retient pas le message : la session part sans résumés ni mémoire", async () => {
    withBrief(async () => {
      throw new Error("Le cœur ne répond pas.");
    });
    const id = start({ thread: true });
    await answeredTurn(id, "Un", "Réponse un.");
    age(id, 7);
    await useAgents.getState().send(id, message("Deux"));
    const history = sessions.at(-1)!.options.history ?? "";
    expect(history).toContain("le dernier échange est ancien");
    expect(history).not.toContain("résumés de session");
    expect(history).toContain("Réponse un.");
    expect(sessions.at(-1)!.session.send).toHaveBeenCalledWith("Deux", [], lastTurn(id).id);
  });

  it("une ancienne conversation, hors du fil, garde sa session et rejoue son historique comme avant", async () => {
    const id = start();
    const first = await answeredTurn(id, "Un", "Réponse un.");
    age(id, 48);
    await useAgents.getState().send(id, message("Deux"));
    expect(sessions).toHaveLength(1);
    expect(first.session.send).toHaveBeenLastCalledWith("Deux", [], lastTurn(id).id);
    expect(notices(id)).toEqual([]);
  });
});

describe("maximum du fil (AP-122)", () => {
  const moved = (id: string, turns: string[]) => ({
    moved: [
      {
        id,
        turns,
        archivedUntil: 5_000,
        archives: [
          {
            ...conversation(id),
            turns: undefined,
            thread: undefined,
            id: `${id}-2026-11`,
            title: "2026-11",
            archive: { of: id, month: "2026-11", part: 1, turns: turns.length },
          },
        ],
      },
    ],
  });
  /** Le cœur range : `answer` remplace sa réponse. */
  const tidies = (answer: () => Promise<unknown>) => {
    const base = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command !== "conversations.tidy") return base(command, args);
      commands.push([command, args]);
      return answer();
    });
  };
  const savedTurns = (id: string) =>
    called("conversations.save")
      .map((args) => (args as { conversation: { id: string; turns: { id: string }[] } }).conversation)
      .filter((saved) => saved.id === id)
      .at(-1)
      ?.turns.map((turn) => turn.id);
  const elsewhere = () => useShell.setState({ view: { kind: "home" } as never });
  /** Un fil de deux échanges terminés, enregistrés. */
  const twoTurns = async () => {
    const id = start({ thread: true });
    await answeredTurn(id, "Un", "Réponse un.");
    await answeredTurn(id, "Deux", "Réponse deux.");
    await useAgents.getState().flush();
    return { id, turns: conversation(id).turns.map((turn) => turn.id) };
  };

  it("un fil que personne ne regarde garde ses échanges récents ; son archive entre dans la liste", async () => {
    const { id, turns } = await twoTurns();
    elsewhere();
    tidies(async () => moved(id, [turns[0]]));
    await tidyAgentThreads();
    expect(called("conversations.tidy")).toEqual([{ busy: [] }]);
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual([turns[1]]);
    expect(conversation(id).archivedUntil).toBe(5_000);
    const archive = useAgents.getState().headers.find((header) => header.archive);
    expect(archive).toMatchObject({ id: `${id}-2026-11`, archive: { of: id, month: "2026-11" } });
    await useAgents.getState().flush();
    expect(savedTurns(id)).toEqual([turns[1]]);
  });

  it("le fil regardé ne bouge pas ; ce qui s’enregistre n’a déjà plus les échanges rangés", async () => {
    const { id, turns } = await twoTurns();
    await useAgents.getState().open(id);
    tidies(async () => moved(id, [turns[0]]));
    await tidyAgentThreads();
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual(turns);
    await useAgents.getState().flush();
    expect(savedTurns(id)).toEqual([turns[1]]);
    // Le fil quitté pour un autre : ils partent.
    await useAgents.getState().open(useAgents.getState().create().id);
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual([turns[1]]);
  });

  it("une fenêtre détachée montre peut-être le fil : il ne bouge pas non plus", async () => {
    const { id, turns } = await twoTurns();
    elsewhere();
    noteMirrors(1);
    tidies(async () => moved(id, [turns[0]]));
    await tidyAgentThreads();
    noteMirrors(0);
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual(turns);
    tidies(async () => ({ moved: [] }));
    await tidyAgentThreads();
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual([turns[1]]);
  });

  it("un fil au travail est dit occupé au cœur", async () => {
    const id = start({ thread: true });
    await useAgents.getState().send(id, message("Un long travail"));
    tidies(async () => ({ moved: [] }));
    await tidyAgentThreads();
    expect(called("conversations.tidy")).toEqual([{ busy: [id] }]);
  });

  it("un cœur qui ne répond pas, ou en panne, ne retire rien et ne retient pas un message", async () => {
    const { id, turns } = await twoTurns();
    elsewhere();
    let answer: (value: unknown) => void = () => undefined;
    tidies(() => new Promise((resolve) => (answer = resolve)));
    const slow = tidyAgentThreads();
    const next = await answeredTurn(id, "Trois", "Réponse trois.");
    expect(next.session.send).toHaveBeenCalled();
    expect(conversation(id).turns).toHaveLength(3);
    // Il répond enfin : le message arrivé entre-temps reste.
    answer(moved(id, [turns[0]]));
    await slow;
    expect(conversation(id).turns.map((turn) => turn.user.text)).toEqual(["Deux", "Trois"]);
    tidies(async () => Promise.reject(new Error("base occupée")));
    await expect(tidyAgentThreads()).rejects.toThrow("base occupée");
    expect(conversation(id).turns).toHaveLength(2);
  });

  it("une réponse arrivée après un changement d’espace ne touche à rien", async () => {
    const { id, turns } = await twoTurns();
    elsewhere();
    tidies(async () => {
      native.invoke.mockImplementation(async (command: string) => (command === "conversations.list" ? [] : null));
      useShell.setState({ snapshot: { ...useShell.getState().snapshot!, path: "/espace-voisin" } });
      await useAgents.getState().load();
      return moved(id, [turns[0]]);
    });
    await tidyAgentThreads();
    expect(useAgents.getState().headers.some((header) => header.archive)).toBe(false);
  });

  it("un enregistrement refusé hors de la conversation se dit une fois, avec « Réessayer », et rien ne se perd", async () => {
    const { id } = await twoTurns();
    elsewhere();
    useNotifications.setState({ items: [], toasts: [] });
    const base = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "conversations.save") throw new Error("disque plein");
      return base(command, args);
    });
    await answeredTurn(id, "Trois", "Réponse trois.");
    await useAgents
      .getState()
      .flush()
      .catch(() => undefined);
    await useAgents
      .getState()
      .flush()
      .catch(() => undefined);
    const told = useNotifications.getState().items.filter((item) => item.title === "Conversation non enregistrée");
    expect(told).toHaveLength(1);
    expect(told[0].description).toContain("disque plein");
    native.invoke.mockImplementation(base);
    told[0].action?.run();
    await vi.waitFor(() => expect(useAgents.getState().saveError).toBeUndefined());
    expect(savedTurns(id)).toHaveLength(3);
  });

  it("la session change au début d’un message, jamais au milieu d’un échange (voix continue)", async () => {
    const id = start({ thread: true });
    for (let turn = 0; turn < 39; turn += 1) await answeredTurn(id, `Message ${turn}`, "Oui.");
    const before = sessions.length;
    await useAgents.getState().send(id, message("Le quarantième"));
    // Le même échange continue : la session ne change pas tant qu’il n’est pas fini.
    sessions.at(-1)!.emit({ type: "status", status: "responding" });
    expect(sessions).toHaveLength(before);
    expect(sessions.at(-1)!.session.close).not.toHaveBeenCalled();
  });
});

describe("messages entre agents : confirmation (le cœur les garde jusque-là)", () => {
  interface Waiting {
    id: string;
    text: string;
  }
  /** La file du cœur : lire ne retire rien, confirmer retire. */
  let queue: Waiting[];
  /** Le cœur ne reçoit pas la confirmation (Alfred fermé juste après le dépôt). */
  let closing: boolean;
  let saved: Map<string, unknown>;

  beforeEach(async () => {
    queue = [];
    closing = false;
    saved = new Map();
    useNotifications.setState({ items: [] } as never);
    const core = native.invoke.getMockImplementation() as (c: string, a?: Record<string, unknown>) => Promise<unknown>;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "roster.lateral.claim") {
        const skip = (args?.skip ?? []) as string[];
        return queue
          .filter((item) => !skip.includes(item.id))
          .slice(0, 50)
          .map((item) => ({
            ...item,
            agent: "alfred",
            agentName: "Alfred",
            peer: "veille",
            peerName: "Veille",
            conversation: null,
            reply: false,
          }));
      }
      if (command === "roster.lateral.delivered") {
        if (closing) throw new Error("fermé");
        queue = queue.filter((item) => item.id !== args?.id);
        return null;
      }
      if (command === "conversations.save") {
        const kept = structuredClone(args?.conversation) as Conversation;
        saved.set(kept.id, kept);
      }
      if (command === "conversations.get") return saved.get(String(args?.id)) ?? null;
      return core(command, args);
    });
    useAgents.setState({ ready: true });
    (await import("./lateral")).resetLateral();
  });

  const pending = async () => (await import("./lateral")).deliverPending(useAgents);
  const thread = () => {
    const id = start();
    useAgents.getState().update(id, { thread: true });
    return id;
  };
  /** Alfred redémarre : seules restent les conversations écrites sur le disque. */
  const restart = async () => {
    (await import("./lateral")).resetLateral();
    const headers = useAgents.getState().headers;
    resetAgentEngine();
    useAgents.setState({ loaded: {}, runtime: {}, headers, ready: true });
  };
  const sent = () => sessions.reduce((total, fake) => total + fake.session.send.mock.calls.length, 0);

  it("arrêt entre le dépôt et la confirmation : confirmé au lancement suivant, jamais redonné à l’agent", async () => {
    const id = thread();
    queue = [{ id: "m1", text: "Le client a payé." }];
    closing = true;
    await pending();
    await vi.waitFor(() => expect(sent()).toBe(1));
    expect(queue).toHaveLength(1);
    await restart();
    closing = false;
    await pending();
    expect(queue).toEqual([]);
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual(["lateral:m1"]);
    expect(sent()).toBe(1);
  });

  it("un message resté dans la file d’un fil occupé n’est pas mis une seconde fois", async () => {
    const id = thread();
    await useAgents.getState().send(id, message("Un"));
    queue = [{ id: "m1", text: "Le client a payé." }];
    closing = true;
    await pending();
    await restart();
    closing = false;
    await pending();
    expect(queue).toEqual([]);
    expect(runtime(id).queued.map((item) => item.id)).toEqual(["lateral:m1"]);
    expect(conversation(id).turns).toHaveLength(1);
  });

  it("une réponse reçue dans le fil ne repart pas quand sa conversation d’origine redevient lisible", async () => {
    const origin = start();
    useAgents.getState().update(origin, { archived: true });
    const id = thread();
    queue = [{ id: "m1", text: "Oui, le 12." }];
    const core = native.invoke.getMockImplementation() as (c: string, a?: Record<string, unknown>) => Promise<unknown>;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      const result = await core(command, args);
      if (command !== "roster.lateral.claim") return result;
      return (result as object[]).map((item) => ({ ...item, reply: true, conversation: origin }));
    });
    closing = true;
    await pending();
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual(["lateral:m1"]);
    useAgents.getState().update(origin, { archived: false });
    closing = false;
    await pending();
    expect(queue).toEqual([]);
    expect(conversation(origin).turns).toEqual([]);
  });

  it("une conversation qui ne s’écrit pas : le message reste en attente, puis part une fois", async () => {
    const id = thread();
    let refused = true;
    const core = native.invoke.getMockImplementation() as (c: string, a?: Record<string, unknown>) => Promise<unknown>;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "conversations.save" && refused) throw new Error("disque plein");
      return core(command, args);
    });
    queue = [{ id: "m1", text: "Le client a payé." }];
    await pending();
    expect(queue).toHaveLength(1);
    refused = false;
    await pending();
    expect(queue).toEqual([]);
    expect(conversation(id).turns.map((turn) => turn.id)).toEqual(["lateral:m1"]);
    expect(sent()).toBe(1);
  });

  /** Un ancien fil de l’agent, archivé, qui a déjà reçu `messageId`, puis le fil courant. */
  const replaced = async (messageId?: string) => {
    const old = thread();
    await useAgents.getState().send(old, message("Ancien"), messageId ? { messageId } : undefined);
    useAgents.getState().update(old, { archived: true });
    await useAgents.getState().persist(old);
    const now = thread();
    await useAgents.getState().persist(now);
    return { old, now };
  };
  const reads = () => {
    const ids: string[] = [];
    const core = native.invoke.getMockImplementation() as (c: string, a?: Record<string, unknown>) => Promise<unknown>;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "conversations.get") ids.push(String(args?.id));
      return core(command, args);
    });
    return ids;
  };

  it("un message neuf ne charge que sa cible, pas les anciens fils", async () => {
    const { now } = await replaced();
    await restart();
    await pending();
    const loaded = reads();
    queue = [{ id: "neuf", text: "Le client a payé." }];
    await pending();
    expect(queue).toEqual([]);
    expect(loaded).toEqual([now]);
  });

  it("au lancement, un message déjà déposé dans un ancien fil est seulement confirmé", async () => {
    const { now } = await replaced("lateral:m1");
    await restart();
    queue = [{ id: "m1", text: "Le client a payé." }];
    const before = sent();
    await pending();
    expect(queue).toEqual([]);
    expect(sent()).toBe(before);
    expect(useAgents.getState().loaded[now]?.turns ?? []).toEqual([]);
  });

  it("120 messages sont tous livrés dans l’ordre ; la file pleine fait attendre, sans erreur", async () => {
    const id = thread();
    await useAgents.getState().send(id, message("Un"));
    queue = Array.from({ length: 120 }, (_, index) => ({ id: `m${index}`, text: `info ${index}` }));
    const expected = queue.map((item) => `lateral:${item.id}`);
    await pending();
    const delivered: string[] = [];
    // Les tours qui finissent vident la file : la livraison reprend seule, sans signal ni minuterie.
    for (const left of [70, 20, 0]) {
      expect(queue).toHaveLength(left);
      delivered.push(...runtime(id).queued.map((item) => item.id));
      useAgents.setState((state) => ({ runtime: { ...state.runtime, [id]: { ...state.runtime[id], queued: [] } } }));
      await vi.waitFor(() => expect(runtime(id).queued).toHaveLength(Math.min(left, 50)));
      await vi.waitFor(() => expect(queue).toHaveLength(Math.max(left - 50, 0)));
    }
    expect(delivered).toEqual(expected);
    expect(useNotifications.getState().items).toEqual([]);
  });

  it("un message qui échoue toujours n’empêche pas les autres, ne boucle pas et ne se dit qu’une fois", async () => {
    thread();
    const real = useAgents.getState().send;
    const send = vi.fn(async (...args: Parameters<typeof real>) => {
      if (args[2]?.messageId === "lateral:bad") throw new Error("dépôt refusé");
      return real(...args);
    });
    useAgents.setState({ send });
    queue = [{ id: "bad", text: "A" }, ...Array.from({ length: 40 }, (_, index) => ({ id: `ok${index}`, text: "B" }))];
    await pending();
    expect(queue.map((item) => item.id)).toEqual(["bad"]);
    await pending();
    expect(send.mock.calls.filter((args) => args[2]?.messageId === "lateral:bad")).toHaveLength(2);
    expect(useNotifications.getState().items.filter((item) => item.description === "dépôt refusé")).toHaveLength(1);
    useAgents.setState({ send: real });
  });
});

describe("conversation d’agent · lancement qui ne répond pas (AP-185)", () => {
  afterEach(() => vi.useRealTimers());

  async function hanging() {
    vi.useFakeTimers();
    vi.mocked(createSession).mockImplementationOnce(() => new Promise<HarnessSession>(() => undefined));
    const id = start();
    void useAgents.getState().send(id, message("Relève mes mails"));
    await vi.advanceTimersByTimeAsync(55_000);
    return id;
  }

  it("dit « Ce tour n’a pas démarré » après 60 s, et le relance", async () => {
    const id = await hanging();
    expect(lastTurn(id).status).toBe("running");
    await vi.advanceTimersByTimeAsync(20_000);
    expect(lastTurn(id)).toMatchObject({ status: "error", error: "Ce tour n’a pas démarré.", notStarted: true });
    await useAgents.getState().retry(id);
    expect(sessions.at(-1)?.session.send).toHaveBeenCalled();
  });

  it("un tour qui a démarré garde tout son temps, même silencieux", async () => {
    vi.useFakeTimers();
    const id = start();
    await useAgents.getState().send(id, message("Long travail"));
    sessions.at(-1)!.emit({ type: "status", status: "responding" });
    // Bien après les 60 s du lancement (la surveillance du silence, à 15 min, reste la sienne).
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    expect(lastTurn(id).status).toBe("running");
  });
});
