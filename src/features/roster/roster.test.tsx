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
import { AGENT_ICONS } from "./agentIcon";
import choices from "./agentIcons.json";
import { guessIcon } from "./iconGuess";
import { freeOf, limitsOf, nextLimits } from "./limits";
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

/** Choisit une valeur dans un champ à étiquettes de la fiche. */
const pick = async (user: ReturnType<typeof userEvent.setup>, field: RegExp, option: RegExp) => {
  await user.click(screen.getByRole("combobox", { name: field }));
  await user.keyboard("{ArrowDown}");
  await user.click(await screen.findByRole("option", { name: option }));
  await user.keyboard("{Escape}");
};

const history = (headers: ConversationHeader[], agent: string, creator: boolean, extra: RosterAgent[] = [veille]) =>
  headers
    .filter((item) => agentOfConversation(item, workingAgents([...builtInAgents(), ...extra], creator)) === agent)
    .map(({ title }) => title);

describe("conversations rangées par agent", () => {
  it("l’entrée du menu porte le logo et la couleur de l’agent (D-722)", () => {
    const iconUrl = "data:image/svg+xml;base64,PHN2Zy8+";
    const [, entry] = agentEntries([], () => "idle", [
      { id: "alfred", name: "Alfred" },
      { ...veille, iconUrl, hue: "green" },
    ]);
    expect(entry).toMatchObject({ iconUrl, hue: "green" });
  });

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

  it("une fiche écrite par un agent travaille tout de suite ; illisible ou retirée, elle ne prend rien", () => {
    const made = workingAgents([...builtInAgents(), { ...veille, createdBy: "agent" }], true);
    expect(made.map((agent) => agent.id)).toEqual(["alfred", "builder", "veille"]);
    const working = workingAgents([...builtInAgents(), { ...veille, error: "agent.json illisible" }], true);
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
      if (command === "roster.save") return { id: "veille" };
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

  it("une fiche écrite par un agent est active : ni « À valider » ni « Valider »", async () => {
    roster = [{ ...veille, createdBy: "agent" }];
    const user = userEvent.setup();
    renderRoster();
    expect(await screen.findByText("Veille")).toBeTruthy();
    expect(screen.queryByText("À valider")).toBeNull();
    await pressRowAction(user, "Veille", "Modifier");
    expect(screen.queryByRole("menuitem", { name: /Valider|Refuser/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /Valider|Refuser/ })).toBeNull();
    expect(await screen.findByRole("dialog")).toBeTruthy();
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
    await pick(user, /Limites/, /avant d’écrire/);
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

  it("une nouvelle fiche a tous les accès et aucune limite (AP-44, AP-55) ; l’icône suit le métier", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm onClose={onClose} />);
    // Rien n’est replié. Les accès viennent du catalogue : là tout de suite, même quand les services ne répondent pas.
    expect(screen.queryByRole("button", { name: "Options avancées" })).toBeNull();
    expect(screen.getByRole("button", { name: /Base de données/ })).toBeTruthy();
    expect(screen.queryByText("Mémoire")).toBeNull();
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Scribe");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Prend les notes des réunions.");
    expect(screen.getByRole("radio", { name: "Micro" })).toHaveProperty("checked", true);
    await user.click(screen.getByRole("button", { name: /Base de données/ }));
    await pick(user, /Limites/, /avant d’écouter/);
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    const saved = calls.find((call) => call.command === "roster.save")?.args as { capabilities: string[] };
    expect(saved).toMatchObject({ withoutAsking: ["espace", "exterieur"] });
    // Pas choisie à la main : le cœur la tire du métier.
    expect(saved).not.toHaveProperty("icon");
    expect(saved.capabilities).toContain("meetings");
    expect(saved.capabilities).not.toContain("db");
  });

  it("une icône choisie part avec la fiche", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={{ ...veille, icon: "newspaper" }} onClose={onClose} />);
    expect(screen.getByRole("radio", { name: "Actualités" })).toHaveProperty("checked", true);
    await user.click(screen.getByRole("radio", { name: "Personnes" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ icon: "users" });
  });

  it("un nouvel agent prend le logo d’une marque ; un logo refusé se dit, et le second essai ne le recrée pas", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const answer = vi.mocked(invoke).getMockImplementation();
    let refused = true;
    vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
      if (command !== "roster.setLook") return answer?.(command, args);
      calls.push({ command, args });
      if (refused) throw new Error("Pas de logo « Telegrame »");
      return { agent: "veille" };
    });
    renderWithSocle(<AgentForm onClose={onClose} />);
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Telegram");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Répond dans Telegram.");
    await user.click(screen.getByRole("radio", { name: "Logo de marque" }));
    // Un logo porte ses couleurs : ni liste d’icônes, ni couleur.
    expect(screen.queryByRole("radiogroup", { name: "Couleur" })).toBeNull();
    const save = () => screen.getByRole("button", { name: "Enregistrer" });
    expect(save().hasAttribute("disabled") || save().getAttribute("aria-disabled") === "true").toBe(true);
    const brand = screen.getByRole("textbox", { name: /Marque/ });
    await user.type(brand, "Telegrame");
    await user.click(save());
    expect((await screen.findAllByText(/Pas de logo « Telegrame »/)).length).toBeGreaterThan(0);
    expect(onClose).not.toHaveBeenCalled();
    refused = false;
    await user.clear(brand);
    await user.type(brand, "Telegram");
    await user.click(save());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    const saves = calls.filter((call) => call.command === "roster.save").map((call) => call.args);
    expect(saves[0]).not.toHaveProperty("existing");
    expect(saves[1]).toMatchObject({ id: "veille", existing: true });
    expect(calls.filter((call) => call.command === "roster.setLook").at(-1)?.args).toEqual({
      id: "veille",
      brand: "Telegram",
    });
  });

  it("une fiche au logo le garde ; revenir à une icône le retire, avec la couleur choisie", async () => {
    const user = userEvent.setup();
    const logo = { ...veille, icon: "newspaper", iconUrl: "data:image/svg+xml;base64,PHN2Zy8+" };
    vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
      calls.push({ command, args });
      if (command === "roster.save" || command === "roster.setLook") return { id: "veille" };
      return new Promise(() => {});
    });
    const onClose = vi.fn();
    const first = renderWithSocle(<AgentForm initial={logo} onClose={onClose} />);
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.some((call) => call.command === "roster.setLook")).toBe(false);
    expect(calls.find((call) => call.command === "roster.save")?.args).not.toHaveProperty("icon");
    first.unmount();
    calls.length = 0;
    renderWithSocle(<AgentForm initial={logo} onClose={() => {}} />);
    await user.click(screen.getByRole("radio", { name: "Icône" }));
    await user.click(screen.getByRole("radio", { name: "Vert" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() =>
      expect(calls.find((call) => call.command === "roster.setLook")?.args).toEqual({
        id: "veille",
        icon: "newspaper",
      }),
    );
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ hue: "green" });
  });

  it("chaque limite est l’inverse d’un droit ; « même pour un brouillon » comprend l’envoi", () => {
    expect(limitsOf(["espace", "exterieur", "ecoute"])).toEqual([]);
    expect(limitsOf([])).toEqual(["exterieur", "brouillon", "espace", "ecoute"]);
    expect(limitsOf(["brouillon", "espace", "ecoute"])).toEqual(["exterieur"]);
    // Aller et retour : aucun droit ne se gagne ni ne se perd en ouvrant la fiche.
    for (const free of [[], ["brouillon"], ["exterieur"], ["espace", "brouillon"], ["ecoute", "exterieur"]] as const)
      expect([...freeOf(limitsOf(free))].sort()).toEqual([...free].sort());
    expect(nextLimits([], ["brouillon"])).toEqual(["brouillon", "exterieur"]);
    expect(nextLimits(["exterieur", "brouillon"], ["brouillon"])).toEqual([]);
    expect(nextLimits(["exterieur", "brouillon"], ["exterieur"])).toEqual(["exterieur"]);
  });

  it("la fiche devine l’icône comme le cœur, et connaît les mêmes icônes", () => {
    expect(choices.map(({ name }) => name)).toEqual(Object.keys(AGENT_ICONS));
    expect(guessIcon("Mails", "")).toBe("mail");
    expect(guessIcon("Aide", "Trie les mails et classe les factures")).toBe("mail");
    expect(guessIcon("Aide", "Rien de connu")).toBe("bot");
  });

  it("la fiche ne porte ni phrase d’accueil ni texte d’explication (AP-42)", () => {
    renderWithSocle(<AgentForm initial={{ ...veille, provider: "opencode" }} onClose={() => {}} />);
    expect(
      screen.queryByText(/vaut accord|En une phrase|Comment il travaille|Choisissez parmi|bac à sable/),
    ).toBeNull();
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
    const field = () => screen.getByRole("combobox", { name: /Version/ });
    await waitFor(() => expect(field()).toHaveProperty("value", "GPT-5"));
    await user.clear(field());
    await user.type(field(), "Opu");
    await user.click(await screen.findByRole("option", { name: /Opus/ }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ model: "anthropic/opus" });

    // Un autre harnais, dont la liste ne se lit pas : la panne se dit, un modèle se tape quand même.
    await user.click(screen.getByRole("button", { name: /Modèle/ }));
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
    expect(await screen.findByRole("button", { name: /Relève des mails/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Tri du soir/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Point du matin/ })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    // Une étape agent n’est pas un déclencheur de fiche ; l’automatisation agentique, si.
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ triggers: ["releve"] });
  });

  it("une fiche existante montre ses capacités cochées, pas celles d’office", async () => {
    renderWithSocle(<AgentForm initial={{ ...veille, capabilities: ["documents"] }} onClose={() => {}} />);
    expect(screen.getByRole("button", { name: /Documents/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Base de données/ })).toBeNull();
  });
});

describe("messages entre agents", () => {
  it("une question part dans le fil de l’agent visé, créé avec le harnais du message", async () => {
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
    // Le fil n’est jamais noté comme une conversation d’échanges (AP-83) : l’utilisateur y parle aussi.
    expect(calls.map((call) => call.command)).toEqual(["roster.lateral.claim"]);
    expect(send).toHaveBeenCalledWith(
      "conv-echanges",
      expect.objectContaining({ text: expect.stringContaining("Le client X") }),
      { messageId: "lateral:m1" },
    );
  });
});
