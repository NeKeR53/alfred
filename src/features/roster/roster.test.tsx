import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
// Le magasin de la coquille lit le thème du système à son chargement ; jsdom n’a pas `matchMedia`.
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent } from "../../lib/native";
import { agentEntries } from "../../shell/agentZone";
import { useShell } from "../../shell/store";
import type { ConversationHeader } from "../agent/model";
import { pressRowAction, renderSections, renderWithSocle } from "../space/sections.test-helper";
import { AgentForm } from "./AgentForm";
import { useRosterSection } from "./RosterSettings";
import { agentOfConversation, builtInAgents, type RosterAgent, workingAgents } from "./store";

const veille: RosterAgent = {
  id: "veille",
  name: "Veille",
  mission: "Surveille les clients.",
  instructions: "",
  skills: [],
  withoutAsking: [],
  triggers: [],
  builtIn: false,
  status: "valid",
  createdBy: "user",
  available: true,
  memorySource: "agent:veille",
};

const header = (id: string, agent?: string) =>
  ({
    id,
    title: `Conversation ${id}`,
    provider: "claude",
    createdAt: Number(id.replace(/\D/g, "")) || 1,
    updatedAt: 1,
    archived: false,
    started: true,
    ...(agent ? { agent } : {}),
  }) as unknown as ConversationHeader;

const history = (headers: ConversationHeader[], agent: string, creator: boolean, extra: RosterAgent[] = [veille]) =>
  headers
    .filter((item) => agentOfConversation(item, workingAgents([...builtInAgents(), ...extra], creator)) === agent)
    .map(({ title }) => title);

describe("conversations rangées par agent", () => {
  it("une conversation sans agent reste à Alfred ; une fiche validée a les siennes", () => {
    const headers = [header("c1"), header("c2", "veille"), header("c3")];
    expect(history(headers, "alfred", false)).toEqual(["Conversation c1", "Conversation c3"]);
    expect(history(headers, "veille", false)).toEqual(["Conversation c2"]);
  });

  it("Builder n’existe que pour le profil créateur ; ailleurs ses conversations reviennent à Alfred", () => {
    const headers = [header("c1"), header("c2", "builder")];
    expect(history(headers, "alfred", false)).toContain("Conversation c2");
    expect(history(headers, "alfred", true)).toEqual(["Conversation c1"]);
    expect(history(headers, "builder", true)).toEqual(["Conversation c2"]);
    const entries = (creator: boolean) =>
      agentEntries(headers, () => "idle", workingAgents([...builtInAgents(), veille], creator)).map(({ id }) => id);
    expect(entries(false)).toEqual(["alfred", "veille"]);
    expect(entries(true)).toEqual(["alfred", "builder", "veille"]);
  });

  it("l’état d’une entrée : questions en attente de ses conversations, et « en cours » tant que l’une travaille", () => {
    const headers = [header("c1"), header("c2", "veille"), header("c3", "veille")];
    const working = workingAgents([...builtInAgents(), veille], false);
    const result = agentEntries(headers, (conversation) => (conversation.id === "c3" ? "working" : "idle"), working, [
      { conversation: "c2" },
      { conversation: "c3" },
      { conversation: "c1" },
      { conversation: "inconnue" },
    ]);
    const of = (id: string) => result.find((entry) => entry.id === id);
    // Une question d’une conversation inconnue revient à Alfred, comme la conversation elle-même.
    expect(of("alfred")).toMatchObject({ questions: 2, working: false });
    expect(of("veille")).toMatchObject({ questions: 2, working: true });
    // Une conversation archivée ne compte plus comme « en cours ».
    const archived = agentEntries(
      [{ ...header("c3", "veille"), archived: true } as ConversationHeader],
      () => "working",
      working,
    );
    expect(archived.find((entry) => entry.id === "veille")?.working).toBe(false);
  });

  it("une fiche à valider ou retirée ne prend aucune conversation", () => {
    const pending = { ...veille, status: "pending" as const };
    const working = workingAgents([...builtInAgents(), pending], true);
    expect(working.map((agent) => agent.id)).toEqual(["alfred", "builder"]);
    expect(agentOfConversation({ agent: "veille" }, working)).toBe("alfred");
    expect(agentOfConversation({ agent: "inconnu" }, working)).toBe("alfred");
  });
});

describe("Réglages › Agent : vos agents", () => {
  let roster: RosterAgent[] | "hang";
  let calls: Array<{ command: string; args: unknown }>;

  beforeEach(() => {
    roster = [veille];
    calls = [];
    vi.mocked(onNativeEvent).mockReturnValue(() => {});
    useShell.setState({ profile: "user", creatorAccess: undefined } as never);
    HTMLDialogElement.prototype.showModal ??= function showModal(this: HTMLDialogElement) {
      this.open = true;
    };
    HTMLDialogElement.prototype.close ??= function close(this: HTMLDialogElement) {
      this.open = false;
    };
    vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
      calls.push({ command, args });
      if (command === "roster.list")
        return roster === "hang"
          ? new Promise(() => {})
          : { agents: [...builtInAgents(), ...roster], creator: useShell.getState().profile === "creator" };
      if (command === "skills.list" || command === "automations.list") return new Promise(() => {});
      if (command === "roster.approve" || command === "roster.save" || command === "roster.decline")
        return { id: "veille" };
      throw new Error(`Commande inattendue : ${command}`);
    });
  });

  const renderRoster = () => renderSections(() => [useRosterSection()], "Agent");

  it("Alfred s’affiche avant la réponse du cœur ; Builder reste caché hors profil créateur", async () => {
    roster = "hang";
    renderRoster();
    expect(await screen.findByText("Alfred")).toBeTruthy();
    expect(screen.queryByText("Builder")).toBeNull();
    expect(screen.queryByText("Veille")).toBeNull();
  });

  it("une fiche préparée par un agent attend « Valider »", async () => {
    roster = [{ ...veille, status: "pending", createdBy: "agent", available: false }];
    const user = userEvent.setup();
    renderRoster();
    expect(await screen.findByText("Veille")).toBeTruthy();
    expect(screen.getByText("À valider")).toBeTruthy();
    await pressRowAction(user, "Veille", "Valider");
    await waitFor(() => expect(calls.some((call) => call.command === "roster.approve")).toBe(true));
    expect(calls.find((call) => call.command === "roster.approve")?.args).toEqual({ id: "veille" });
  });

  it("une modification proposée d’une fiche validée se valide ou se refuse à part (AP-20)", async () => {
    roster = [
      {
        ...veille,
        change: ["Consignes complétées : « Cherche le contexte dans la mémoire. »", "Lancé aussi par : Brouillons"],
      },
    ];
    const user = userEvent.setup();
    renderRoster();
    expect(await screen.findByText("Modification proposée")).toBeTruthy();
    expect(
      screen.getByText(
        "Modification proposée par un agent : Consignes complétées : « Cherche le contexte dans la mémoire. » ; Lancé aussi par : Brouillons.",
      ),
    ).toBeTruthy();
    // Une fiche validée garde sa version : pas d’étiquette « À valider », pas de « Valider » seul.
    expect(screen.queryByText("À valider")).toBeNull();
    await pressRowAction(user, "Veille", "Refuser la modification");
    await waitFor(() => expect(calls.some((call) => call.command === "roster.decline")).toBe(true));
    expect(calls.find((call) => call.command === "roster.decline")?.args).toEqual({ id: "veille" });
    await pressRowAction(user, "Veille", "Valider la modification");
    await waitFor(() => expect(calls.some((call) => call.command === "roster.approve")).toBe(true));
    expect(calls.find((call) => call.command === "roster.approve")?.args).toEqual({ id: "veille" });
  });

  it("le profil créateur voit Builder, fourni d’office", async () => {
    useShell.setState({ profile: "creator" } as never);
    renderRoster();
    expect(await screen.findByText("Builder")).toBeTruthy();
    expect(screen.getByText("Profil créateur seulement")).toBeTruthy();
  });

  it("la fiche se remplit et s’enregistre alors que skills et automatisations ne répondent jamais", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm onClose={onClose} />);
    expect(screen.getByText("Lecture des skills…")).toBeTruthy();
    expect(screen.getByText("Lecture des automatisations…")).toBeTruthy();
    const save = screen.getByRole("button", { name: "Enregistrer" });
    expect(save.hasAttribute("disabled") || save.getAttribute("aria-disabled") === "true").toBe(true);
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Veille");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Surveille les clients.");
    await user.click(screen.getByRole("checkbox", { name: "Écrire dans son dossier de travail" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({
      name: "Veille",
      mission: "Surveille les clients.",
      skills: [],
      provider: null,
      withoutAsking: ["exterieur", "ecoute"],
      triggers: [],
    });
  });

  it("la fiche propose tous les skills, de l’espace et du poste, les actifs d’abord (AP-40)", async () => {
    const other = vi.mocked(invoke).getMockImplementation();
    const local = (name: string, active: boolean) => ({
      name,
      dir: `/moi/.claude/skills/${name}`,
      path: `/moi/.claude/skills/${name}/SKILL.md`,
      active,
      inSpace: false,
      origin: "Claude Code",
      folder: "~/.claude/skills",
    });
    vi.mocked(invoke).mockImplementation(async (command, args) =>
      command === "skills.list"
        ? {
            space: [{ name: "meteo", dir: "/e/skills/meteo", path: "", active: false, inSpace: true }],
            local: [local("atls", false), local("gog", true), local("meteo", false)],
          }
        : other?.(command, args),
    );
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    const field = await screen.findByRole("combobox", { name: /Skills autorisés/ });
    await waitFor(() => expect(screen.queryByText("Lecture des skills…")).toBeNull());
    await user.click(field);
    await user.keyboard("{ArrowDown}");
    const options = await screen.findAllByRole("option");
    expect(options.map((option) => /gog|meteo|atls/.exec(option.textContent ?? "")?.[0])).toEqual([
      "gog",
      "meteo",
      "atls",
    ]);
    await user.click(options[0]);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ skills: ["gog"] });
  });

  it("une nouvelle fiche a tous les droits et toutes les capacités (AP-44) ; on en décoche, services muets", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm onClose={onClose} />);
    // Les capacités viennent du catalogue : là tout de suite, même quand skills et automatisations ne répondent pas.
    await user.click(screen.getByRole("button", { name: "Options avancées" }));
    expect(screen.getByText("Capacités d’Alfred")).toBeTruthy();
    expect(screen.getByRole("checkbox", { name: "Base de données" })).toHaveProperty("checked", true);
    for (const box of screen.getAllByRole("checkbox")) expect(box).toHaveProperty("checked", true);
    expect(screen.queryByRole("checkbox", { name: "Mémoire" })).toBeNull();
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Scribe");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Prend les notes des réunions.");
    await user.click(screen.getByRole("checkbox", { name: "Base de données" }));
    await user.click(screen.getByRole("checkbox", { name: /Lancer l’écoute d’une réunion/ }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    const saved = calls.find((call) => call.command === "roster.save")?.args as { capabilities: string[] };
    expect(saved).toMatchObject({ withoutAsking: ["espace", "exterieur"] });
    expect(saved.capabilities).toContain("meetings");
    expect(saved.capabilities).not.toContain("db");
  });

  it("la case brouillon : seule, comprise dans « Agir chez un service », jamais donnée en la décochant", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
    const draft = () => screen.getByRole("checkbox", { name: /Créer un brouillon chez un service/ });
    const outside = screen.getByRole("checkbox", { name: /Agir chez un service/ });
    expect(draft()).toHaveProperty("checked", false);
    // Agir chez un service : la case brouillon se montre cochée et ne se change plus.
    await user.click(outside);
    expect(draft()).toHaveProperty("checked", true);
    expect(draft()).toHaveProperty("disabled", true);
    await user.click(screen.getByRole("checkbox", { name: /Lancer l’écoute d’une réunion/ }));
    // Décochée : le brouillon, jamais choisi, ne reste pas.
    await user.click(outside);
    expect(draft()).toHaveProperty("checked", false);
    expect(draft()).toHaveProperty("disabled", false);
    await user.click(draft());
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    const saved = calls.find((call) => call.command === "roster.save")?.args as { withoutAsking: string[] };
    expect([...saved.withoutAsking].sort()).toEqual(["brouillon", "ecoute"]);
  });

  it("la fiche ne porte ni phrase d’accueil ni texte d’explication (AP-42)", () => {
    renderWithSocle(<AgentForm initial={{ ...veille, provider: "opencode" }} onClose={() => {}} />);
    expect(
      screen.queryByText(/vaut accord|En une phrase|Comment il travaille|Choisissez parmi|bac à sable/),
    ).toBeNull();
    // Capacités et dossiers : repliés.
    expect(screen.queryByText("Capacités d’Alfred")).toBeNull();
  });

  it("le modèle se choisit parmi ceux du harnais ; changer de harnais l’oublie", async () => {
    const other = vi.mocked(invoke).getMockImplementation();
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command !== "agents.models") return other?.(command, args);
      if ((args as { provider?: string }).provider === "codex") throw new Error("codex absent");
      return [
        { id: "openai/gpt-5", name: "GPT-5", efforts: [] },
        { id: "anthropic/opus", name: "Opus", efforts: [] },
      ];
    });
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(
      <AgentForm initial={{ ...veille, provider: "opencode", model: "openai/gpt-5" }} onClose={onClose} />,
    );
    const field = () => screen.getByRole("combobox", { name: /Modèle/ });
    await waitFor(() => expect(field()).toHaveProperty("value", "GPT-5"));
    await user.clear(field());
    await user.type(field(), "Opu");
    await user.click(await screen.findByRole("option", { name: /Opus/ }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ model: "anthropic/opus" });

    // Un autre harnais, dont la liste ne se lit pas : la panne se dit, un modèle se tape quand même.
    await user.click(screen.getByRole("button", { name: /Harnais/ }));
    await user.click(await screen.findByRole("option", { name: "Codex" }));
    expect(field()).toHaveProperty("value", "Par défaut");
    await user.clear(field());
    await user.type(field(), "gpt-x");
    expect(await screen.findByText(/codex absent/)).toBeTruthy();
    await user.click(await screen.findByRole("option", { name: /gpt-x/ }));
    expect(field()).toHaveProperty("value", "gpt-x");
  });

  it("les automatisations de l’agent sont celles de son panneau ; celle qu’il répond est prise par la fiche", async () => {
    const other = vi.mocked(invoke).getMockImplementation();
    const item = (id: string, name: string, action: unknown, owner: string) => ({ id, name, action, owner });
    const agent = { kind: "agent", instruction: "x", maxMinutes: 10 };
    vi.mocked(invoke).mockImplementation(async (command, args) =>
      command === "automations.list"
        ? {
            automations: [
              item("releve", "Relève des mails", agent, "veille"),
              item(
                "etape",
                "Tri du soir",
                { kind: "steps", steps: [{ agent: { id: "veille", instruction: "x" } }] },
                "veille",
              ),
              item("autre", "Point du matin", agent, "alfred"),
            ],
          }
        : other?.(command, args),
    );
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={{ ...veille, triggers: [] }} onClose={onClose} />);
    expect(await screen.findByRole("checkbox", { name: "Relève des mails" })).toHaveProperty("checked", true);
    expect(screen.getByRole("checkbox", { name: "Tri du soir" })).toHaveProperty("checked", true);
    expect(screen.getByRole("checkbox", { name: "Point du matin" })).toHaveProperty("checked", false);
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    // Une étape agent n’est pas un déclencheur de fiche ; l’automatisation agentique, si.
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ triggers: ["releve"] });
  });

  it("une fiche existante montre ses capacités cochées, pas celles d’office", async () => {
    renderWithSocle(<AgentForm initial={{ ...veille, capabilities: ["documents"] }} onClose={() => {}} />);
    await userEvent.click(screen.getByRole("button", { name: "Options avancées" }));
    expect(screen.getByRole("checkbox", { name: "Documents" })).toHaveProperty("checked", true);
    expect(screen.getByRole("checkbox", { name: "Base de données" })).toHaveProperty("checked", false);
  });
});

describe("messages entre agents", () => {
  it("une question part dans le fil de l’agent visé, créé avec le harnais du message, rattaché par le cœur", async () => {
    const { useAgents } = await import("../agent/store");
    const { deliverPending } = await import("./lateral");
    const calls: Array<{ command: string; args: unknown }> = [];
    vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
      calls.push({ command, args });
      if (command === "roster.lateral.claim")
        return [
          {
            id: "m1",
            agent: "veille",
            agentName: "Veille",
            peer: "compta",
            peerName: "Compta",
            conversation: null,
            reply: false,
            text: "[Question de Compta (compta)] Le client X a-t-il payé ?",
            provider: "codex",
          },
        ];
      if (command === "roster.lateral.attach") return null;
      throw new Error(`Commande inattendue : ${command}`);
    });
    const create = vi.fn(() => ({ id: "conv-echanges" }) as never);
    const send = vi.fn(async () => undefined);
    const ensureLoaded = vi.fn(async () => undefined);
    // Aucune conversation de Veille : son fil est créé (AP-15), plus de conversation « Échanges avec … ».
    useAgents.setState({ create, send, ensureLoaded, ready: true, headers: [] } as never);
    await deliverPending();
    expect(create).toHaveBeenCalledWith(
      expect.objectContaining({ agent: "veille", thread: true, title: "Veille", provider: "codex" }),
    );
    expect(calls.find((call) => call.command === "roster.lateral.attach")?.args).toEqual({
      agent: "veille",
      peer: "compta",
      conversation: "conv-echanges",
    });
    expect(send).toHaveBeenCalledWith(
      "conv-echanges",
      expect.objectContaining({ text: expect.stringContaining("Le client X") }),
      { messageId: "lateral:m1" },
    );
  });
});
