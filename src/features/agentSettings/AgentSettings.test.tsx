import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
// Seuls le catalogue des modèles et la détection des CLI sont simulés ; le reste des harnais est le vrai.
vi.mock("../agent/harness", async (original) => ({
  ...(await original<typeof import("../agent/harness")>()),
  listModels: vi.fn(),
}));
vi.mock("../agent/harness/native", async (original) => ({
  ...(await original<typeof import("../agent/harness/native")>()),
  probe: vi.fn(),
}));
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
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { checkHarnesses, listModels, type Provider, useHarnesses } from "../agent/harness";
import { probe } from "../agent/harness/native";
import { useAgentPreferences } from "../agent/panel/agentPreferences";
import { useAgents } from "../agent/store";
import { type SkillsList, useSkills } from "../skills/store";
import { pressRowAction, renderSections } from "../space/sections.test-helper";
import { useAgentSections, validateTextEditorCommand, versionNumber } from "./AgentSettings";

const renderAgent = () => renderSections(useAgentSections, "Agent");

let settings: Array<Record<string, unknown>>;
let codexModelsFail: boolean;
let settingsFail: boolean;
let skills: SkillsList | "hang";
let activations: Array<Record<string, unknown>>;

beforeEach(async () => {
  settings = [];
  codexModelsFail = true;
  settingsFail = false;
  activations = [];
  skills = {
    space: [
      {
        name: "pptx-maison",
        description: "Crée des présentations au format maison, avec les gabarits et les logos de l’entreprise",
        dir: "/tmp/espace/skills/pptx-maison",
        path: "/tmp/espace/skills/pptx-maison/SKILL.md",
        active: false,
        inSpace: false,
      },
    ],
    local: [
      {
        name: "relire",
        description: "Relit un texte",
        dir: "/Users/lea/.claude/skills/relire",
        path: "/Users/lea/.claude/skills/relire/SKILL.md",
        active: false,
        origin: "Claude Code",
        folder: "~/.claude/skills",
        inSpace: false,
      },
    ],
  };
  useSkills.setState({ list: undefined, failure: undefined, updatedAt: undefined });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  useNotifications.getState().clear();
  useShell.setState({ snapshot: { path: "/tmp/espace" } as never });
  useAgents.setState({ ready: true, defaults: { provider: "claude", autonomy: "ask", models: {} } });
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "idle",
  });
  HTMLDialogElement.prototype.showModal ??= function showModal(this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function close(this: HTMLDialogElement) {
    this.open = false;
  };
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    if (command === "settings.get") return null;
    if (command === "conversations.list") return [];
    if (command === "skills.list") return skills === "hang" ? new Promise(() => {}) : skills;
    if (command === "skills.setActive") {
      activations.push(args);
      if (args.name === "refuse") throw new Error("Refusé.");
      return null;
    }
    if (command === "settings.set") {
      if (settingsFail) throw new Error("Disque plein.");
      settings.push(args);
      return null;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
  vi.mocked(probe).mockImplementation(async (provider: Provider) =>
    provider === "claude"
      ? { installed: true, version: "2.1.0", loggedIn: true }
      : provider === "codex"
        ? { installed: true, version: "0.50.0", loggedIn: false }
        : { installed: false },
  );
  // Alfred vérifie les harnais à son démarrage : Claude Code et Codex sont installés, OpenCode ne l’est pas.
  useHarnesses.setState({ probes: {} });
  await checkHarnesses();
  vi.mocked(listModels).mockImplementation(async (provider: Provider) => {
    if (provider === "codex" && codexModelsFail) throw new Error("Non connecté.");
    if (provider === "opencode") throw new Error("CLI introuvable.");
    return provider === "claude"
      ? [
          { id: "opus", name: "Opus", efforts: ["low", "medium", "high"] },
          { id: "haiku", name: "Haiku", efforts: [] },
        ]
      : [{ id: "gpt-5", name: "GPT-5", efforts: ["minimal", "high"] }];
  });
});

const lastDefaults = () => settings.filter((item) => item.key === "agents.defaults").at(-1)?.value;
const lastSetting = (key: string) => settings.filter((item) => item.key === key).at(-1)?.value;

/** La pastille d’une ligne `selects` : « <valeur> : <partie> », dans le groupe nommé par la ligne. */
const chip = (row: string, part: "Modèle" | "Raisonnement") =>
  within(screen.getByRole("group", { name: row })).queryByRole("button", { name: new RegExp(` : ${part}$`) });

/** Ouvre la pastille d’une ligne et rend les choix de son menu (titres de section compris dans les groupes). */
async function openChip(user: ReturnType<typeof userEvent.setup>, row: string, part: "Modèle" | "Raisonnement") {
  await waitFor(() => expect(chip(row, part)).not.toBeNull());
  await user.click(chip(row, part) as HTMLElement);
  return screen.findByRole("menu");
}

async function pick(
  user: ReturnType<typeof userEvent.setup>,
  row: string,
  part: "Modèle" | "Raisonnement",
  option: string,
) {
  const menu = await openChip(user, row, part);
  await user.click(within(menu).getByRole("menuitemradio", { name: option }));
}

it("garde le numéro seul de la version d’un harnais", () => {
  expect(versionNumber("2.1.323 (Claude Code)")).toBe("2.1.323");
  expect(versionNumber("codex-cli 0.169.0")).toBe("0.169.0");
  expect(versionNumber("opencode v2.4.3")).toBe("2.4.3");
  expect(versionNumber("1.0.0-beta.2")).toBe("1.0.0-beta.2");
  expect(versionNumber(null)).toBeUndefined();
});

it("montre une ligne par harnais, avec un seul état", async () => {
  renderAgent();
  // Un seul Badge par ligne, le plus important ; OpenCode, absent de ce poste, le dit.
  expect(await screen.findByText("Connecté")).toBeInTheDocument();
  expect(screen.getByText("Non connecté")).toBeInTheDocument();
  expect(screen.getByText("Non installé")).toBeInTheDocument();
  // La version se lit en code, hors de la description (D-454).
  expect(screen.getByText("2.1.0")).toBeInTheDocument();
  expect(screen.queryByText(/Version 2\.1\.0/)).toBeNull();
  expect(screen.queryByText(/Installé ·/)).toBeNull();
  // Les modèles d’un harnais non installé ne se lisent pas.
  expect(listModels).not.toHaveBeenCalledWith("opencode", expect.anything());
  expect(listModels).toHaveBeenCalledWith("codex", "/tmp/espace");
  expect(screen.queryByRole("button", { name: "Choisir les modèles affichés de OpenCode" })).toBeNull();
});

it("enregistre le modèle et l’effort des conversations dans deux pastilles", async () => {
  const user = userEvent.setup();
  renderAgent();
  await waitFor(() => expect(chip("Conversations", "Modèle")).toHaveTextContent("Modèle par défaut"));
  // Le modèle par défaut n’a qu’un niveau : pas de pastille d’effort.
  expect(chip("Conversations", "Raisonnement")).toBeNull();

  // Une section par harnais installé ; un catalogue illisible le dit dans sa section, sans bloquer le reste.
  const menu = await openChip(user, "Conversations", "Modèle");
  const groups = within(menu).getAllByRole("group");
  expect(groups[0]).toHaveAccessibleName("Claude Code");
  expect(groups[1]).toHaveAccessibleName("Codex");
  expect(within(menu).getByText(/Liste des modèles indisponible : Non connecté\./)).toBeInTheDocument();
  await user.click(within(menu).getByRole("menuitemradio", { name: "Opus" }));
  await waitFor(() =>
    expect(lastDefaults()).toMatchObject({ provider: "claude", models: { claude: { model: "opus" } } }),
  );

  // L’effort : « Effort par défaut », puis les seuls niveaux du modèle.
  const efforts = await openChip(user, "Conversations", "Raisonnement");
  expect(
    within(efforts)
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent),
  ).toEqual(["Raisonnement par défaut", "Faible", "Moyen", "Élevé"]);
  await user.click(within(efforts).getByRole("menuitemradio", { name: "Élevé" }));
  await waitFor(() => expect(lastDefaults()).toMatchObject({ models: { claude: { model: "opus", effort: "high" } } }));

  // Un modèle sans ce niveau repart de l’effort par défaut.
  await pick(user, "Conversations", "Modèle", "Haiku");
  await waitFor(() => expect(lastDefaults()).toMatchObject({ models: { claude: { model: "haiku" } } }));
  expect((lastDefaults() as { models: { claude: { effort?: string } } }).models.claude.effort).toBeUndefined();

  // Le harnais se déduit du modèle.
  codexModelsFail = false;
  await user.click(screen.getByRole("button", { name: "Vérifier de nouveau les agents" }));
  await pick(user, "Conversations", "Modèle", "GPT-5");
  await waitFor(() =>
    expect(lastDefaults()).toMatchObject({ provider: "codex", models: { codex: { model: "gpt-5" } } }),
  );
});

it("règle l’autonomie par trois choix visibles, et rétablit après un échec", async () => {
  const user = userEvent.setup();
  renderAgent();
  const group = await screen.findByRole("radiogroup", { name: "Autonomie par défaut" });
  expect(within(group).getAllByRole("radio")).toHaveLength(3);
  expect(within(group).getByRole("radio", { name: /Demander hors de ses dossiers/ })).toBeChecked();
  expect(within(group).getByText(/carte d’accord pour lancer une commande/)).toBeVisible();
  await user.click(within(group).getByRole("radio", { name: /Toujours demander/ }));
  await waitFor(() => expect(lastDefaults()).toMatchObject({ autonomy: "strict" }));

  settingsFail = true;
  await user.click(within(group).getByRole("radio", { name: /Ne jamais demander/ }));
  await waitFor(() => expect(useAgents.getState().defaults.autonomy).toBe("strict"));
  await waitFor(() => expect(within(group).getByRole("radio", { name: /Toujours demander/ })).toBeChecked());
});

it("choisit les modèles affichés d’un harnais, depuis sa ligne ou le pied du menu", async () => {
  const user = userEvent.setup();
  renderAgent();
  expect(await screen.findByText(/2 modèles affichés sur 2/)).toBeInTheDocument();
  // Vérifier les harnais relit aussi leurs modèles.
  vi.mocked(listModels).mockClear();
  await user.click(screen.getByRole("button", { name: "Vérifier de nouveau les agents" }));
  await waitFor(() => expect(listModels).toHaveBeenCalledWith("claude", "/tmp/espace"));
  await pressRowAction(user, "Claude Code", "Choisir les modèles affichés de Claude Code");
  const dialog = await screen.findByRole("dialog", { name: "Modèles Claude Code" });
  expect(within(dialog).getByText(/2 affichés sur 2/)).toBeInTheDocument();
  await user.click(within(dialog).getByRole("checkbox", { name: /Haiku/ }));
  await waitFor(() => expect(lastSetting("agents.shownModels")).toEqual({ claude: ["opus"] }));
  expect(within(dialog).getByText(/1 affiché sur 2/)).toBeInTheDocument();
  // La recherche filtre la liste sans rien changer.
  await user.type(within(dialog).getByRole("combobox", { name: /modèles Claude Code/ }), "opu");
  await waitFor(() => expect(within(dialog).queryByRole("checkbox", { name: /Haiku/ })).toBeNull());
  await user.click(within(dialog).getByRole("button", { name: "Tout masquer" }));
  await waitFor(() => expect(lastSetting("agents.shownModels")).toEqual({ claude: [] }));
  await user.click(within(dialog).getByRole("button", { name: "Fermer" }));
  expect(await screen.findByText(/0 modèles affichés sur 2/)).toBeInTheDocument();
  // Masqués, les modèles ne sont plus proposés ; le pied du menu rouvre le choix.
  const menu = await openChip(user, "Conversations", "Modèle");
  const [claude] = within(menu).getAllByRole("group");
  expect(
    within(claude)
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent),
  ).toEqual(["Modèle par défaut"]);
  await user.click(within(menu).getByRole("menuitem", { name: "Choisir les modèles affichés…" }));
  expect(await screen.findByRole("dialog", { name: "Modèles Claude Code" })).toBeInTheDocument();
});

it("enregistre le nommage et les pages, « Comme les conversations » par défaut", async () => {
  const user = userEvent.setup();
  renderAgent();
  await waitFor(() => expect(chip("Titre des conversations", "Modèle")).toHaveTextContent("Comme les conversations"));
  expect(chip("Titre des conversations", "Raisonnement")).toBeNull();
  await waitFor(() => expect(chip("Conversations", "Modèle")).not.toBeNull());
  await pick(user, "Titre des conversations", "Modèle", "Opus");
  await waitFor(() => expect(lastSetting("agents.titling")).toEqual({ provider: "claude", model: "opus" }));
  await pick(user, "Titre des conversations", "Raisonnement", "Faible");
  await waitFor(() =>
    expect(lastSetting("agents.titling")).toEqual({ provider: "claude", model: "opus", effort: "low" }),
  );
  await pick(user, "Titre des conversations", "Modèle", "Comme les conversations");
  await waitFor(() => expect(lastSetting("agents.titling")).toBeNull());

  await pick(user, "Pages et fonctions", "Modèle", "Haiku");
  await waitFor(() => expect(lastSetting("agents.pageModel")).toEqual({ provider: "claude", model: "haiku" }));
  // Le modèle des pages ne touche ni à celui des conversations.
  expect(lastDefaults()).toBeUndefined();
});

it("garde visible un harnais réglé pour les pages puis désinstallé", async () => {
  const user = userEvent.setup();
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: { provider: "opencode" }, textEditor: null },
    status: "ready",
  });
  renderAgent();
  const menu = await openChip(user, "Pages et fonctions", "Modèle");
  expect(within(menu).getByRole("group", { name: "OpenCode (non installé)" })).toBeInTheDocument();
  expect(within(menu).getByRole("menuitemradio", { name: "Modèle par défaut", checked: true })).toBeInTheDocument();
});

it("active l’éditeur de texte, enregistre une commande valide, puis le désactive", async () => {
  const user = userEvent.setup();
  renderAgent();
  expect(screen.queryByRole("textbox", { name: "Commande de lancement" })).toBeNull();
  await user.click(await screen.findByRole("switch", { name: "Activer l’éditeur de texte" }));
  const input = await screen.findByRole("textbox", { name: "Commande de lancement" });
  await waitFor(() => expect(input).toBeEnabled());
  await user.type(input, "code{Enter}");
  expect(await screen.findByText("Ajoutez {{directory}} pour transmettre le dossier à l’éditeur.")).toBeInTheDocument();
  expect(lastSetting("agents.textEditor")).toBeUndefined();
  await user.clear(input);
  await user.type(input, 'code -n "{{{{directory}}"{Enter}');
  await waitFor(() => expect(lastSetting("agents.textEditor")).toEqual({ command: 'code -n "{{directory}}"' }));
  await user.click(screen.getByRole("switch", { name: "Activer l’éditeur de texte" }));
  await waitFor(() => expect(lastSetting("agents.textEditor")).toBeNull());
  await waitFor(() => expect(screen.queryByRole("textbox", { name: "Commande de lancement" })).toBeNull());
});

it("valide la commande de l’éditeur comme OneApp", () => {
  expect(validateTextEditorCommand("")).toBe("Saisissez la commande de lancement de l’éditeur.");
  expect(validateTextEditorCommand('code "{{directory}}')).toBe("Fermez les guillemets de la commande de l’éditeur.");
  expect(validateTextEditorCommand('code "{{directory}}"')).toBeUndefined();
});

it("liste les skills de l’espace et du poste, une ligne chacun, et active d’un clic", async () => {
  const user = userEvent.setup();
  renderAgent();
  const table = await screen.findByRole("grid", { name: "Skills de l’espace de travail" });
  const row = within(table).getByRole("row", { name: /pptx-maison/ });
  // La description suit le nom sur la même ligne (précision en ligne), l’interrupteur est dans sa colonne.
  expect(within(row).getByText(/Crée des présentations/)).toBeInTheDocument();
  const toggle = within(row).getByRole("switch", { name: "Activer pptx-maison" });
  expect(toggle).not.toBeChecked();
  await user.click(toggle);
  expect(toggle).toBeChecked();
  await waitFor(() => expect(activations).toEqual([{ name: "pptx-maison", active: true }]));
  // Effet immédiat, sans attendre de relecture.
  expect(useSkills.getState().list?.space[0]?.active).toBe(true);
  const local = screen.getByRole("grid", { name: "Skills du poste" });
  expect(within(local).getByRole("row", { name: /relire/ })).toHaveTextContent("Claude Code · ~/.claude/skills");
});

it("s’affiche tout de suite quand la lecture des skills ne répond jamais", async () => {
  skills = "hang";
  renderAgent();
  // Le reste de la rubrique est là ; seules les deux sections des skills attendent, en squelettes.
  expect(await screen.findByRole("switch", { name: "Activer l’éditeur de texte" })).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Skills" })).toBeInTheDocument();
  expect(screen.queryByRole("grid", { name: "Skills de l’espace de travail" })).toBeNull();
});

it("replie les agents installés et l’éditeur de texte sous « Avancé »", async () => {
  const user = userEvent.setup();
  renderSections(useAgentSections, "Agent", { fold: true });
  expect(await screen.findByRole("heading", { name: "Autonomie" })).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Agents installés" })).toBeNull();
  expect(screen.queryByRole("heading", { name: "Éditeur de texte" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Avancé" }));
  expect(await screen.findByRole("heading", { name: "Agents installés" })).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Éditeur de texte" })).toBeInTheDocument();
});
