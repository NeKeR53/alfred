import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const native = vi.hoisted(() => ({ invoke: vi.fn(), onNativeEvent: vi.fn() }));
vi.mock("../../lib/native", async (original) => ({
  ...(await original<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: native.onNativeEvent,
}));

import { searchIcons } from "../../shell/iconSearch";
import { useShell } from "../../shell/store";
import { answerTurn, type FakeSession, fakeAgents } from "../agent/harness/fakeNative.test-helper";
import { useHarnesses } from "../agent/harness/installed";
import { useAgentPreferences } from "../agent/panel/agentPreferences";
import { useAgents } from "../agent/store";
import { withDrawing } from "../roster/agentDrawing";
import { AgentIcon } from "../roster/agentIcon";
import { drawingData, libraryDrawing } from "../roster/iconLibrary";
import type { RosterAgent } from "../roster/store";
import { renderWithSocle } from "../space/sections.test-helper";
import { AgentForm } from "./AgentForm";
import words from "./iconWords.json";

const badminton: RosterAgent = {
  id: "badminton",
  name: "Badminton",
  mission: "Suit l’équipe D2.",
  icon: "bot",
  instructions: "",
  skills: [],
  triggers: [],
  builtIn: false,
  createdBy: "user",
  available: true,
  memorySource: "agent:badminton",
};

const glyph = libraryDrawing("shuttlecock");
if (!glyph) throw new Error("shuttlecock absent");

/** Ce que répondrait le cœur à l’aperçu : un dessin pour un SVG d’une couleur, sinon l’image seule. */
const previewOf = (args: { svg?: string; data?: string }) => ({
  data: args.data ?? "data:image/svg+xml;base64,PHN2Zy8+",
  glyph: args.svg?.includes("deux-couleurs") ? null : glyph,
});

let calls: [string, Record<string, unknown>][];
const called = (command: string) => calls.filter(([name]) => name === command).map(([, args]) => args);

beforeEach(() => {
  calls = [];
  native.onNativeEvent.mockReturnValue(() => undefined);
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    calls.push([command, args]);
    if (command === "roster.previewLook") return previewOf(args);
    if (command === "roster.save") return { id: "badminton" };
    if (command === "skills.list" || command === "automations.list") return new Promise(() => {});
    return null;
  });
  useShell.setState({ snapshot: { path: "/e", name: "E", modules: [] } } as never);
  useAgents.setState({
    ready: true,
    defaults: { provider: "claude", autonomy: "ask", models: { claude: { model: "sonnet" } } },
  });
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "ready",
  });
  useHarnesses.setState({ probes: {} });
  HTMLDialogElement.prototype.showModal ??= function showModal(this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function close(this: HTMLDialogElement) {
    this.open = false;
  };
});

async function open(initial: RosterAgent = badminton) {
  const user = userEvent.setup();
  const onClose = vi.fn();
  const view = renderWithSocle(<AgentForm initial={initial} onClose={onClose} />);
  await user.click(screen.getByRole("button", { name: "Changer l’icône" }));
  const panel = within(await screen.findByRole("dialog", { name: "Icône" }));
  await panel.findByRole("combobox", { name: /les icônes/ });
  return { user, onClose, panel, view };
}

const search = async (user: ReturnType<typeof userEvent.setup>, panel: ReturnType<typeof within>, text: string) => {
  await user.clear(panel.getByRole("combobox", { name: /les icônes/ }));
  await user.type(panel.getByRole("combobox", { name: /les icônes/ }), text);
  // La recherche part après le délai du champ.
  await panel.findByRole("button", { name: `Créer « ${text} »` });
};

const save = async (user: ReturnType<typeof userEvent.setup>, onClose: ReturnType<typeof vi.fn>) => {
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
};

describe("recherche d’icônes en français (AP-164)", () => {
  const names = Object.keys(words);
  const found = (query: string) => searchIcons(query, names, words);

  it("trouve sans accent ni majuscule, au singulier et au pluriel", () => {
    expect(found("badminton")[0]).toBe("shuttlecock");
    expect(found("Vélo")).toContain("bike");
    expect(found("velo")).toEqual(found("vélos"));
    expect(found("cuisine").slice(0, 10)).toEqual(expect.arrayContaining(["chef-hat", "cooking-pot"]));
    expect(found("bike")[0]).toBe("bike");
    expect(found("zzzz")).toEqual([]);
  });

  it("sans les mots, cherche dans les noms comme le menu", () => {
    expect(searchIcons("chef hat", names)).toEqual(["chef-hat"]);
  });
});

describe("volet d’icône", () => {
  it("chercher, choisir, enregistrer : une icône de la liste part par son nom", async () => {
    const { user, panel, onClose } = await open();
    await search(user, panel, "vélo");
    expect(panel.getByRole("radio", { name: "bike" })).toBeTruthy();
    await search(user, panel, "cuisine");
    await user.click(panel.getByRole("radio", { name: "Cuisine" }));
    expect(called("roster.setLook")).toEqual([]);
    await user.keyboard("{Escape}");
    await save(user, onClose);
    expect(called("roster.save")[0]).toMatchObject({ icon: "chef-hat" });
    expect(called("roster.setLook")).toEqual([]);
  });

  it("une icône hors de la liste part en dessin, après la fiche", async () => {
    const { user, panel, onClose } = await open();
    await search(user, panel, "badminton");
    expect(panel.getByRole("radiogroup", { name: "Proche : sport" })).toBeTruthy();
    await user.click(panel.getByRole("radio", { name: "shuttlecock" }));
    await user.keyboard("{Escape}");
    await save(user, onClose);
    expect(called("roster.save")[0]).not.toHaveProperty("icon");
    expect(called("roster.setLook")).toEqual([{ id: "badminton", data: drawingData(glyph) }]);
  });

  it("Entrée prend la première icône et ferme le volet ; les flèches parcourent la grille ; Échap ferme", async () => {
    const { user, panel, onClose } = await open();
    await user.type(panel.getByRole("combobox", { name: /les icônes/ }), "badminton{Enter}");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Icône" })).toBeNull());
    await user.click(screen.getByRole("button", { name: "Changer l’icône" }));
    const again = within(await screen.findByRole("dialog", { name: "Icône" }));
    const current = await again.findByRole("radio", { name: "Icône actuelle" });
    current.focus();
    await user.keyboard("{ArrowRight}");
    expect(again.getByRole("radio", { name: "Courrier" })).toHaveProperty("checked", true);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Icône" })).toBeNull());
    await save(user, onClose);
    expect(called("roster.save")[0]).toMatchObject({ icon: "mail" });
  });

  it("importer un SVG : aperçu par le cœur, puis enregistré seulement avec la fiche", async () => {
    const { user, panel, onClose, view } = await open();
    await user.click(panel.getByRole("button", { name: "Importer" }));
    const input = view.baseElement.querySelector<HTMLInputElement>('input[type="file"]');
    if (!input) throw new Error("champ de fichier absent");
    await user.upload(input, new File(["<svg/>"], "icone.svg", { type: "image/svg+xml" }));
    await waitFor(() => expect(called("roster.previewLook")).toHaveLength(1));
    await panel.findByRole("combobox", { name: /les icônes/ });
    expect(called("roster.setLook")).toEqual([]);
    await user.keyboard("{Escape}");
    await save(user, onClose);
    expect(called("roster.setLook")[0]).toMatchObject({ id: "badminton", data: expect.stringContaining("base64,") });
  });

  it("Annuler ne laisse rien", async () => {
    const { user, panel, onClose } = await open();
    await search(user, panel, "cuisine");
    await user.click(panel.getByRole("radio", { name: "Cuisine" }));
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Annuler" }));
    expect(onClose).toHaveBeenCalled();
    expect(called("roster.save")).toEqual([]);
    expect(called("roster.setLook")).toEqual([]);
  });

  it("un agent qui a un dessin le montre à sa teinte, sans image", () => {
    const agent = withDrawing({ ...badminton, iconUrl: "data:image/svg+xml;base64,PHN2Zy8+", glyph });
    expect(agent).not.toHaveProperty("iconUrl");
    const { container } = renderWithSocle(<AgentIcon id={agent.id} glyph={agent.glyph} size={16} />);
    expect(container.querySelector("img")).toBeNull();
    const svg = container.querySelector("svg");
    expect(svg?.getAttribute("viewBox")).toBe("0 0 24 24");
    expect(svg?.querySelectorAll("path")).toHaveLength(2);
  });
});

describe("créer une icône (faux harnais)", () => {
  /** Une réponse par tour : un SVG, une panne, ou rien (le tour reste ouvert). */
  type Answer = { svg: string } | { error: string } | null;

  function harness(answers: Answer[]): FakeSession[] {
    let turn = 0;
    return fakeAgents(native, (session) => {
      const answer = answers[turn++];
      if (!answer) return;
      if ("error" in answer) session.emit({ type: "error", message: answer.error }, { type: "status", status: "idle" });
      else answerTurn(session, JSON.stringify(answer), answer);
    });
  }

  const create = async (user: ReturnType<typeof userEvent.setup>, panel: ReturnType<typeof within>) => {
    await user.click(panel.getByRole("button", { name: "Créer" }));
    const field = panel.getByRole("textbox", { name: /Décrire l’icône/ });
    await user.clear(field);
    await user.type(field, "un volant{Enter}");
  };

  it("aperçu, Refaire, Garder", async () => {
    const sessions = harness([{ svg: "<svg>1</svg>" }, { svg: "<svg>2</svg>" }]);
    const { user, panel, onClose } = await open();
    await create(user, panel);
    await user.click(await panel.findByRole("button", { name: "Refaire" }));
    await waitFor(() => expect(sessions).toHaveLength(2));
    expect(sessions[0]?.sent[0]).toContain("un volant");
    expect(sessions[0]?.args).toMatchObject({ provider: "claude", oneShot: true });
    await user.click(await panel.findByRole("button", { name: "Garder" }));
    expect(called("roster.setLook")).toEqual([]);
    await save(user, onClose);
    expect(called("roster.setLook")).toHaveLength(1);
  });

  it("une réponse sans dessin est redemandée une seule fois, puis l’erreur se dit", async () => {
    const sessions = harness([{ svg: "<svg>deux-couleurs</svg>" }, { svg: "<svg>deux-couleurs</svg>" }]);
    const { user, panel } = await open();
    await create(user, panel);
    expect(await panel.findByText(/pas un dessin d’une seule couleur/)).toBeTruthy();
    expect(sessions).toHaveLength(2);
    expect(sessions[1]?.sent[0]).toContain("n’a pas convenu");
  });

  it("la panne du harnais se dit ; rien n’est changé", async () => {
    harness([{ error: "Not logged in" }]);
    const { user, panel } = await open();
    await create(user, panel);
    expect(await panel.findByText(/Icône non créée : Not logged in/)).toBeTruthy();
    expect(called("roster.previewLook")).toEqual([]);
  });

  it("pendant l’attente le volet reste utilisable, et « Annuler » arrête le tour", async () => {
    const sessions = harness([null]);
    const { user, panel } = await open();
    await create(user, panel);
    await waitFor(() => expect(sessions[0]?.sent).toHaveLength(1));
    await user.click(panel.getByRole("button", { name: "Retour" }));
    expect(panel.getByRole("combobox", { name: /les icônes/ })).toBeTruthy();
    await user.click(panel.getByRole("button", { name: "Créer" }));
    await user.click(panel.getByRole("button", { name: "Annuler" }));
    await waitFor(() => expect(sessions[0]?.closed).toBe(true));
    expect(panel.getByRole("button", { name: "Créer" })).toBeTruthy();
  });
});
