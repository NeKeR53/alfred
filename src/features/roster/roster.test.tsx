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
import { agentZoneSections } from "../../shell/agentZone";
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

const sections = (headers: ConversationHeader[], creator: boolean, extra: RosterAgent[] = [veille]) => {
  const working = workingAgents([...builtInAgents(), ...extra], creator);
  return agentZoneSections(headers, () => "idle", working, false);
};
const titles = (section: { rows: Array<{ label: string }> } | undefined) => section?.rows.map((row) => row.label);

describe("conversations rangées par agent", () => {
  it("une conversation sans agent reste à Alfred ; une fiche validée a sa section", () => {
    const result = sections([header("c1"), header("c2", "veille"), header("c3")], false);
    expect(result.map((section) => section.agent.id)).toEqual(["alfred", "veille"]);
    expect(titles(result[0])).toEqual(["Conversation c3", "Conversation c1"]);
    expect(titles(result[1])).toEqual(["Conversation c2"]);
  });

  it("Builder n’existe que pour le profil créateur ; ailleurs ses conversations reviennent à Alfred", () => {
    const headers = [header("c1"), header("c2", "builder")];
    const outsider = sections(headers, false);
    expect(outsider.map((section) => section.agent.id)).toEqual(["alfred", "veille"]);
    expect(titles(outsider[0])).toContain("Conversation c2");
    const creator = sections(headers, true);
    expect(creator.map((section) => section.agent.id)).toEqual(["alfred", "builder", "veille"]);
    expect(titles(creator.find((section) => section.agent.id === "builder"))).toEqual(["Conversation c2"]);
  });

  it("l’état d’une entrée : questions en attente de ses conversations, et « en cours » tant que l’une travaille", () => {
    const headers = [header("c1"), header("c2", "veille"), header("c3", "veille")];
    const working = workingAgents([...builtInAgents(), veille], false);
    const result = agentZoneSections(
      headers,
      (conversation) => (conversation.id === "c3" ? "working" : "idle"),
      working,
      false,
      "created",
      ["c2", "c3", "c1", "inconnue"],
    );
    const of = (id: string) => result.find((section) => section.agent.id === id);
    // Une question d’une conversation inconnue revient à Alfred, comme la conversation elle-même.
    expect(of("alfred")).toMatchObject({ questions: 2, working: false });
    expect(of("veille")).toMatchObject({ questions: 2, working: true });
    // Une conversation archivée ne compte plus comme « en cours ».
    const archived = agentZoneSections(
      [{ ...header("c3", "veille"), archived: true } as ConversationHeader],
      () => "working",
      working,
      false,
    );
    expect(archived.find((section) => section.agent.id === "veille")?.working).toBe(false);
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
      if (command === "roster.approve" || command === "roster.save") return { id: "veille" };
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
    expect(screen.getByText("Lecture des skills de l’espace…")).toBeTruthy();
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
      withoutAsking: ["espace"],
      triggers: [],
    });
  });
});

describe("messages entre agents", () => {
  it("une question part dans une conversation d’échanges neuve de l’agent visé, rattachée par le cœur", async () => {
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
    useAgents.setState({ create, send } as never);
    await deliverPending();
    expect(create).toHaveBeenCalledWith(
      expect.objectContaining({ agent: "veille", title: "Échanges avec Compta", provider: "codex" }),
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
