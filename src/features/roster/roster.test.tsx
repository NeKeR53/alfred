import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.mock("../agent/threadActions", async (original) => ({
  ...(await original<typeof import("../agent/threadActions")>()),
  openThread: vi.fn(),
}));

import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { ConversationHeader } from "../agent/model";
import { openThread } from "../agent/threadActions";
import { agentEntries } from "../agentPanel/agentZone";
import { AgentForm } from "../agentSettings/AgentForm";
import { useRosterRubric } from "../agentSettings/RosterSettings";
import { renderSections, renderWithSocle } from "../space/sections.test-helper";
import { AGENT_ICONS } from "./agentIcon";
import choices from "./agentIcons.json";
import { AgentLogoIcon } from "./agentLogo";
import { guessIcon } from "./iconGuess";
import { markHue } from "./markHue";
import { agentOfConversation, builtInAgents, type RosterAgent, workingAgents } from "./store";

const veille: RosterAgent = {
  id: "veille",
  name: "Veille",
  mission: "Surveille les clients.",
  instructions: "",
  skills: [],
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
      if (command === "roster.remove") return { paused: ["releve"] };
      if (command === "roster.restore") return { id: "veille" };
      throw new Error(`Commande inattendue : ${command}`);
    });
  });

  /** Ouvre le volet d’icône de la fiche ; il se charge à l’ouverture. */
  const openIcons = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(screen.getByRole("button", { name: "Changer l’icône" }));
    return within(await screen.findByRole("dialog", { name: "Icône" }));
  };

  const renderRoster = () =>
    renderSections(() => {
      const { actions, section } = useRosterRubric();
      return { actions, sections: [section] };
    }, "Agents");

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
    await user.click(screen.getByRole("button", { name: /Veille/ }));
    expect(screen.queryByRole("menuitem", { name: /Valider|Refuser/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /Valider|Refuser/ })).toBeNull();
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("le profil créateur voit Builder", async () => {
    useShell.setState({ profile: "creator" } as never);
    renderRoster();
    expect(await screen.findByText("Builder")).toBeTruthy();
  });

  it("la tuile d’Alfred ouvre son fil ; celle d’une fiche ouvre la fiche, qui sait supprimer l’agent", async () => {
    const user = userEvent.setup();
    renderRoster();
    await user.click(await screen.findByRole("button", { name: /^Alfred/ }));
    expect(openThread).toHaveBeenCalledWith("alfred");
    expect(screen.queryByRole("dialog")).toBeNull();
    await user.click(await screen.findByRole("button", { name: /Veille/ }));
    const card = within(await screen.findByRole("dialog"));
    await user.click(card.getByRole("button", { name: "Plus d'actions" }));
    await user.click(await screen.findByRole("menuitem", { name: "Supprimer" }));
    const confirm = within(await screen.findByRole("alertdialog", { name: "Supprimer Veille ?" }));
    expect(calls.some((call) => call.command === "roster.remove")).toBe(false);
    await user.click(confirm.getByRole("button", { name: "Supprimer" }));
    await waitFor(() => expect(calls.find((call) => call.command === "roster.remove")?.args).toEqual({ id: "veille" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // AP-165 : une seule annonce, qui dit la pause et sait rendre l’agent.
    const told = useNotifications.getState().items.filter((entry) => entry.title === "Veille est retiré");
    expect(told).toHaveLength(1);
    expect(told[0]?.description).toBe("1 automatisation en pause");
    expect(told[0]?.action?.label).toBe("Annuler");
    told[0]?.action?.run();
    await waitFor(() =>
      expect(calls.find((call) => call.command === "roster.restore")?.args).toEqual({ id: "veille" }),
    );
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
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({
      name: "Veille",
      mission: "Surveille les clients.",
      skills: [],
      provider: null,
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
    const field = await screen.findByRole("combobox", { name: /^Skills/ });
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

  it("une nouvelle fiche marche sans rien cocher, sans champ « Limites » (AP-95, AP-100) ; l’icône suit le métier", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm onClose={onClose} />);
    // Rien n’est replié.
    expect(screen.queryByRole("button", { name: "Options avancées" })).toBeNull();
    // Rien à cocher : « Accès à Alfred » a disparu, le micro est donné, les autorisations sont celles d’Alfred (AP-100).
    expect(screen.queryByText(/Accès à Alfred|Base de données|Services en ligne/)).toBeNull();
    expect(screen.getByRole("checkbox", { name: "Accès au micro" })).toHaveProperty("checked", true);
    expect(screen.getByRole("button", { name: /Celles d’Alfred/ })).toBeTruthy();
    expect(screen.queryByText("Mémoire")).toBeNull();
    await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Scribe");
    await user.type(screen.getByRole("textbox", { name: /Mission/ }), "Prend les notes des réunions.");
    const panel = await openIcons(user);
    expect(await panel.findByRole("radio", { name: "Micro" })).toHaveProperty("checked", true);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    const saved = calls.find((call) => call.command === "roster.save")?.args;
    // Ni limite ni accord sur la fiche (AP-95), Codex compris.
    expect(saved).not.toHaveProperty("withoutAsking");
    expect(screen.queryByText(/Limites|Demander avant/)).toBeNull();
    // Pas choisie à la main : le cœur la tire du métier.
    expect(saved).not.toHaveProperty("icon");
    expect(saved).not.toHaveProperty("capabilities");
    expect(saved).toMatchObject({ modules: [], autonomy: null, microphone: true });
  });

  it("une icône choisie part avec la fiche", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={{ ...veille, icon: "newspaper" }} onClose={onClose} />);
    const panel = await openIcons(user);
    expect(await panel.findByRole("radio", { name: "Actualités" })).toHaveProperty("checked", true);
    await user.click(panel.getByRole("radio", { name: "Personnes" }));
    await user.keyboard("{Escape}");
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
    const choose = async (name: string) => {
      const panel = await openIcons(user);
      await user.click(await panel.findByRole("button", { name: "Logo d’une marque" }));
      await user.type(panel.getByRole("textbox", { name: /Marque/ }), `${name}{Enter}`);
    };
    await choose("Telegrame");
    expect(screen.getByText("Logo « Telegrame » : cherché à l’enregistrement.")).toBeTruthy();
    const save = () => screen.getByRole("button", { name: "Enregistrer" });
    await user.click(save());
    expect((await screen.findAllByText(/Pas de logo « Telegrame »/)).length).toBeGreaterThan(0);
    expect(onClose).not.toHaveBeenCalled();
    refused = false;
    await choose("Telegram");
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
    const panel = await openIcons(user);
    await user.click(await panel.findByRole("radio", { name: "Actualités" }));
    await user.click(panel.getByRole("radio", { name: "Vert" }));
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() =>
      expect(calls.find((call) => call.command === "roster.setLook")?.args).toEqual({
        id: "veille",
        icon: "newspaper",
      }),
    );
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ hue: "green" });
  });

  it("la fiche devine l’icône comme le cœur, et connaît les mêmes icônes", () => {
    expect(choices.map(({ name }) => name)).toEqual(Object.keys(AGENT_ICONS));
    expect(guessIcon("Mails", "")).toBe("mail");
    expect(guessIcon("Aide", "Trie les mails et classe les factures")).toBe("mail");
    expect(guessIcon("Aide", "Rien de connu")).toBe("bot");
  });

  it("les icônes de la vie courante, sans mot trop court", () => {
    expect(Object.keys(AGENT_ICONS)).toEqual(
      expect.arrayContaining(["bottle-wine", "chef-hat", "sprout", "car", "dumbbell", "book-open", "paw-print"]),
    );
    expect(Object.keys(AGENT_ICONS).at(-1)).toBe("bot");
    expect(guessIcon("Cave", "Gère ma cave à vin")).toBe("bottle-wine");
    expect(guessIcon("Chef", "Planifie les repas de la semaine")).toBe("chef-hat");
    expect(guessIcon("Coach", "Suit le sport et la musculation")).toBe("dumbbell");
    expect(guessIcon("Aide", "Prépare la livraison")).toBe("rocket");
    expect(guessIcon("Aide", "Automatise les relevés")).toBe("bot");
    expect(guessIcon("Aide", "Répond sur le chat")).toBe("message-square");
    expect(guessIcon("Aide", "Repasse sur les tickets")).toBe("ticket");
    expect(guessIcon("Aide", "Suit les transports")).toBe("bot");
    expect(guessIcon("Aide", "Redémarre ce qui plante sur les serveurs")).toBe("server");
  });

  it("une icône de la liste n’est pas un logo : elle prend la teinte de l’agent", () => {
    const cave = { id: "cave", name: "Cave", icon: "bottle-wine", hue: "red" as const };
    expect(markHue(cave)).toBe("red");
    const { container } = renderWithSocle(<AgentLogoIcon id={cave.id} icon={cave.icon} size={14} />);
    expect(container.querySelector("svg.lucide-bottle-wine")).toBeTruthy();
    expect(container.querySelector("img")).toBeNull();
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

  it("les automatisations de l’agent sont celles de son panneau ; la fiche n’en prend aucune (A-36)", async () => {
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
    // Plus rien ne lance un agent sans son script : être responsable suffit, la fiche ne change pas.
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({ triggers: [] });
  });

  it("les autorisations sont celles d’Alfred d’office ; un choix part avec la fiche (AP-100)", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithSocle(<AgentForm initial={{ ...veille, microphone: false }} onClose={onClose} />);
    expect(screen.getByRole("checkbox", { name: "Accès au micro" })).toHaveProperty("checked", false);
    await user.click(screen.getByRole("button", { name: /Celles d’Alfred/ }));
    await user.click(await screen.findByRole("option", { name: "Ne jamais demander" }));
    await user.click(screen.getByRole("button", { name: "Enregistrer" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls.find((call) => call.command === "roster.save")?.args).toMatchObject({
      autonomy: "auto",
      microphone: false,
    });
  });

  describe("outils du harnais (AP-102)", () => {
    const saved = () => calls.filter((call) => call.command === "roster.save").at(-1)?.args;
    /** Le harnais donne ces serveurs, ne répond jamais, ou est en panne. */
    const answer = (servers: (provider: string) => Promise<string[]>) => {
      const other = vi.mocked(invoke).getMockImplementation();
      vi.mocked(invoke).mockImplementation(async (command, args) =>
        command === "agents.servers" ? servers((args as { provider: string }).provider) : other?.(command, args),
      );
    };
    beforeEach(() => useShell.setState({ snapshot: { path: "/e", name: "E", modules: [] } as unknown as Snapshot }));

    it("tout est donné d’office ; la fiche garde ce qu’on retire", async () => {
      answer(async () => ["figma", "github"]);
      const user = userEvent.setup();
      const onClose = vi.fn();
      renderWithSocle(<AgentForm initial={veille} onClose={onClose} />);
      for (const name of ["Recherche web", "Sous-agents"])
        expect(screen.getByRole("checkbox", { name })).toHaveProperty("checked", true);
      await screen.findByRole("combobox", { name: /Serveurs MCP/ });
      await user.click(screen.getByRole("checkbox", { name: "Recherche web" }));
      await user.click(screen.getByRole("button", { name: /figma/ }));
      await user.click(screen.getByRole("button", { name: "Enregistrer" }));
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(saved()).toMatchObject({ removedTools: ["web"], removedServers: ["figma"] });
    });

    it("sans serveur, le champ n’apparaît pas ; un serveur retiré reste à rendre", async () => {
      const asked: string[] = [];
      answer(async (provider) => {
        asked.push(provider);
        return [];
      });
      const { unmount } = renderWithSocle(<AgentForm initial={{ ...veille, provider: "codex" }} onClose={() => {}} />);
      await waitFor(() => expect(asked).toEqual(["codex"]));
      expect(screen.queryByRole("combobox", { name: /Serveurs MCP/ })).toBeNull();
      unmount();
      renderWithSocle(<AgentForm initial={{ ...veille, removedServers: ["figma"] }} onClose={() => {}} />);
      expect(screen.getByRole("combobox", { name: /Serveurs MCP/ })).toBeTruthy();
    });

    it("un harnais qui ne répond jamais laisse la fiche utilisable ; une panne se dit", async () => {
      answer(() => new Promise(() => {}));
      const user = userEvent.setup();
      const onClose = vi.fn();
      const { unmount } = renderWithSocle(
        <AgentForm initial={{ ...veille, removedServers: ["figma"] }} onClose={onClose} />,
      );
      await user.click(screen.getByRole("button", { name: "Enregistrer" }));
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(saved()).toMatchObject({ removedTools: [], removedServers: ["figma"] });
      unmount();
      answer(async () => {
        throw new Error("harnais muet");
      });
      renderWithSocle(<AgentForm initial={veille} onClose={() => {}} />);
      expect(await screen.findByText(/Les serveurs MCP n’ont pas pu être lus : harnais muet/)).toBeTruthy();
    });
  });

  describe("modules attachés (AP-100)", () => {
    const module = (id: string, name: string) => ({ id, name, code: "" }) as unknown as Snapshot["modules"][number];
    const saved = () => calls.find((call) => call.command === "roster.save")?.args;
    beforeEach(() => {
      const modules = [module("gmail", "Gmail"), module("histoires", "Histoires")];
      useShell.setState({ snapshot: { path: "/e", name: "E", modules } as unknown as Snapshot });
    });
    afterEach(() => useShell.setState({ snapshot: null }));
    const choose = async (user: ReturnType<typeof userEvent.setup>, name: RegExp) => {
      await user.click(screen.getByRole("combobox", { name: /^Modules/ }));
      await user.keyboard("{ArrowDown}");
      await user.click(await screen.findByRole("option", { name }));
      await user.keyboard("{Escape}");
    };

    it("un module choisi part avec la fiche ; le secret muet ne bloque rien", async () => {
      const other = vi.mocked(invoke).getMockImplementation();
      vi.mocked(invoke).mockImplementation((command, args) =>
        command === "ai.secret.list" ? new Promise(() => {}) : (other?.(command, args) as Promise<never>),
      );
      const user = userEvent.setup();
      const onClose = vi.fn();
      renderWithSocle(<AgentForm initial={{ ...veille, modules: ["histoires"] }} onClose={onClose} />);
      await choose(user, /Gmail/);
      await user.click(screen.getByRole("button", { name: "Enregistrer" }));
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(saved()).toMatchObject({ modules: ["histoires", "gmail"] });
    });

    it("un module désinstallé reste sur la fiche et se dit", async () => {
      const user = userEvent.setup();
      const onClose = vi.fn();
      renderWithSocle(<AgentForm initial={{ ...veille, modules: ["gmail", "parti"] }} onClose={onClose} />);
      expect(screen.getByText("« parti » n’est plus dans l’espace.")).toBeTruthy();
      await user.click(screen.getByRole("button", { name: "Enregistrer" }));
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      expect(saved()).toMatchObject({ modules: ["gmail", "parti"] });
    });
  });
});

describe("messages entre agents", () => {
  it("une question part dans le fil de l’agent visé, créé avec le harnais du message", async () => {
    const { useAgents } = await import("../agent/store");
    const { deliverPending } = await import("../agent/lateral");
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
      if (command === "roster.lateral.delivered") return null;
      throw new Error(`Commande inattendue : ${command}`);
    });
    const create = vi.fn(() => ({ id: "conv-echanges" }) as never);
    const send = vi.fn(async (id: string, _message: unknown, options?: { messageId?: string }) => {
      useAgents.setState({ loaded: { [id]: { id, turns: [{ id: options?.messageId }] } } } as never);
    });
    const ensureLoaded = vi.fn(async () => undefined);
    // Aucune conversation de Veille : son fil est créé (AP-15), plus de conversation « Échanges avec … ».
    useAgents.setState({ create, send, ensureLoaded, persist: async () => true, ready: true, headers: [] } as never);
    await deliverPending(useAgents);
    expect(create).toHaveBeenCalledWith(
      expect.objectContaining({ agent: "veille", thread: true, title: "Veille", provider: "codex" }),
    );
    // Le fil n’est jamais noté comme une conversation d’échanges (AP-83) : l’utilisateur y parle aussi.
    expect(calls.map((call) => call.command)).toEqual(["roster.lateral.claim", "roster.lateral.delivered"]);
    expect(calls[1].args).toEqual({ id: "m1" });
    expect(send).toHaveBeenCalledWith(
      "conv-echanges",
      expect.objectContaining({ text: expect.stringContaining("Le client X") }),
      { messageId: "lateral:m1" },
    );
  });

  describe("signal reçu pendant un dépôt", () => {
    const message = (id: string) => ({
      id,
      agent: "veille",
      agentName: "Veille",
      peer: "compta",
      peerName: "Compta",
      conversation: "c1",
      reply: true,
      text: id,
    });
    /** Chaque lecture rend le lot suivant ; le dépôt de A reste en cours jusqu’à `release`. */
    async function setup(batches: Array<string[] | Error>, failing: string[] = []) {
      const { useAgents } = await import("../agent/store");
      const { deliverPending } = await import("../agent/lateral");
      let claims = 0;
      vi.mocked(invoke).mockImplementation(async (command) => {
        if (command === "roster.lateral.delivered") return null;
        if (command !== "roster.lateral.claim") throw new Error(`Commande inattendue : ${command}`);
        const batch = batches[claims++] ?? [];
        if (batch instanceof Error) throw batch;
        return batch.map(message);
      });
      let release = () => {};
      const held = new Promise<void>((resolve) => {
        release = resolve;
      });
      const delivered: string[] = [];
      const turns: Array<{ id?: string }> = [];
      const send = vi.fn(async (_id: string, { text }: { text: string }, options?: { messageId?: string }) => {
        if (text === "A") await held;
        if (failing.includes(text)) throw new Error("dépôt refusé");
        turns.push({ id: options?.messageId });
        delivered.push(text);
      });
      useAgents.setState({
        send,
        ensureLoaded: async () => undefined,
        persist: async () => true,
        ready: true,
        headers: [],
        runtime: {},
        loaded: { c1: { id: "c1", turns } },
      } as never);
      return {
        deliverPending: () => deliverPending(useAgents),
        send,
        delivered,
        release: () => release(),
        claims: () => claims,
      };
    }

    it("la file est relue : B arrivé pendant le dépôt de A est déposé, une fois, après A", async () => {
      const { deliverPending, send, delivered, release, claims } = await setup([["A"], ["B"]]);
      const first = deliverPending();
      await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
      let served = false;
      const second = deliverPending().then(() => {
        served = true;
      });
      expect(served).toBe(false);
      expect(send).toHaveBeenCalledTimes(1);
      release();
      await Promise.all([first, second]);
      expect(delivered).toEqual(["A", "B"]);
      expect(send).toHaveBeenCalledTimes(2);
      expect(claims()).toBe(2);
    });

    it("trois signaux pendant un dépôt donnent une seule relecture de plus", async () => {
      const { deliverPending, send, delivered, release, claims } = await setup([["A"], ["B", "C", "D"]]);
      const first = deliverPending();
      await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
      const others = [deliverPending(), deliverPending(), deliverPending()];
      release();
      await Promise.all([first, ...others]);
      expect(delivered).toEqual(["A", "B", "C", "D"]);
      expect(claims()).toBe(2);
    });

    it("un dépôt de A refusé n’empêche pas B", async () => {
      const { deliverPending, send, delivered, release } = await setup([["A"], ["B"]], ["A"]);
      const first = deliverPending();
      await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
      const second = deliverPending();
      release();
      await Promise.all([first, second]);
      expect(delivered).toEqual(["B"]);
    });

    it("une lecture en panne s’arrête là, jusqu’au prochain signal", async () => {
      const { deliverPending, delivered, claims } = await setup([new Error("cœur muet"), ["B"]]);
      await Promise.all([deliverPending(), deliverPending()]);
      expect(claims()).toBe(1);
      await deliverPending();
      expect(delivered).toEqual(["B"]);
      expect(claims()).toBe(2);
    });
  });
});
