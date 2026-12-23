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
import { useSecrets } from "../aiModels/secret";
import { renderSections } from "../space/sections.test-helper";
import { useAnswerTab } from "./AnswerTab";
import { versionNumber } from "./programs";

const renderAnswer = () => renderSections(useAnswerTab, "Modèles");

let settings: Array<Record<string, unknown>>;
let stamps: { provider: Provider; model: string }[];
let codexModelsFail: boolean;
let settingsFail: boolean;

beforeEach(async () => {
  settings = [];
  stamps = [];
  codexModelsFail = true;
  settingsFail = false;
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  useNotifications.getState().clear();
  useSecrets.setState({ listing: undefined, error: undefined });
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
    if (command === "ai.secret.setModel") {
      const { provider, model, secret } = args as { provider: Provider; model: string; secret: boolean };
      stamps = stamps.filter((entry) => entry.provider !== provider || entry.model !== model);
      if (secret) stamps.push({ provider, model });
    }
    if (command.startsWith("ai.secret."))
      return { models: { remote: [], harness: [...stamps] }, modules: [], service: null };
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

/** La carte d’un harnais. */
const card = async (name: string) =>
  within((await screen.findByText(name, { selector: "[data-program] span" })).closest("[data-program]") as HTMLElement);

it("une carte par harnais : prêt avec ses modèles, à connecter ou à installer avec la seule chose à faire", async () => {
  renderAnswer();
  const claude = await card("Claude Code");
  expect(claude.getByText(/2\.1\.0/)).toBeInTheDocument();
  expect(await claude.findByRole("checkbox", { name: /Opus/ })).toBeChecked();
  expect((await card("Codex")).getByText("codex login")).toBeInTheDocument();
  expect((await card("OpenCode")).queryByRole("checkbox")).toBeNull();
  // Les modèles d’un harnais non installé ne se lisent pas.
  expect(listModels).not.toHaveBeenCalledWith("opencode", expect.anything());
});

it("enregistre le modèle des réponses dans sa pastille, et l’effort sur son échelle", async () => {
  const user = userEvent.setup();
  renderAnswer();
  await waitFor(() => expect(chip("Pour vous répondre", "Modèle")).toHaveTextContent("Modèle par défaut"));
  // Le modèle par défaut n’a qu’un niveau : pas de pastille d’effort.
  expect(chip("Pour vous répondre", "Raisonnement")).toBeNull();

  // Une section par harnais installé ; un catalogue illisible le dit dans sa section, sans bloquer le reste.
  const menu = await openChip(user, "Pour vous répondre", "Modèle");
  const groups = within(menu).getAllByRole("group");
  expect(groups[0]).toHaveAccessibleName("Claude Code");
  expect(groups[1]).toHaveAccessibleName("Codex");
  expect(within(menu).getByText(/Liste des modèles indisponible : Non connecté\./)).toBeInTheDocument();
  await user.click(within(menu).getByRole("menuitemradio", { name: "Opus" }));
  await waitFor(() =>
    expect(lastDefaults()).toMatchObject({ provider: "claude", models: { claude: { model: "opus" } } }),
  );

  // L’effort : une échelle avec les seuls niveaux du modèle, sans pastille.
  expect(chip("Pour vous répondre", "Raisonnement")).toBeNull();
  await user.click(await screen.findByRole("radio", { name: /Élevé/ }));
  await waitFor(() => expect(lastDefaults()).toMatchObject({ models: { claude: { model: "opus", effort: "high" } } }));

  // Un modèle sans ce niveau repart de l’effort par défaut.
  await pick(user, "Pour vous répondre", "Modèle", "Haiku");
  await waitFor(() => expect(lastDefaults()).toMatchObject({ models: { claude: { model: "haiku" } } }));
  expect((lastDefaults() as { models: { claude: { effort?: string } } }).models.claude.effort).toBeUndefined();

  // Le harnais se déduit du modèle.
  codexModelsFail = false;
  await user.click(screen.getByRole("button", { name: "Vérifier de nouveau les harnais" }));
  await pick(user, "Pour vous répondre", "Modèle", "GPT-5");
  await waitFor(() =>
    expect(lastDefaults()).toMatchObject({ provider: "codex", models: { codex: { model: "gpt-5" } } }),
  );
});

it("coche les modèles proposés d’un harnais ; tous cochés, le réglage s’efface ; il en reste toujours un", async () => {
  const user = userEvent.setup();
  renderAnswer();
  const claude = await card("Claude Code");
  await user.click(await claude.findByRole("checkbox", { name: /Haiku/ }));
  await waitFor(() => expect(lastSetting("agents.shownModels")).toEqual({ claude: ["opus"] }));
  const writes = settings.length;
  await user.click(claude.getByRole("checkbox", { name: /Opus/ }));
  await waitFor(() =>
    expect(useNotifications.getState().items[0]).toMatchObject({ title: "Gardez au moins un modèle" }),
  );
  expect(settings).toHaveLength(writes);
  expect(claude.getByRole("checkbox", { name: /Opus/ })).toBeChecked();
  await user.click(claude.getByRole("checkbox", { name: /Haiku/ }));
  await waitFor(() => expect(lastSetting("agents.shownModels")).toEqual({}));
});

it("au-delà de douze modèles, le choix s’ouvre dans une fenêtre avec recherche", async () => {
  vi.mocked(listModels).mockImplementation(async () =>
    Array.from({ length: 13 }, (_, index) => ({ id: `m${index}`, name: `Modèle ${index}`, efforts: [] })),
  );
  const user = userEvent.setup();
  renderAnswer();
  await user.click(await screen.findByRole("button", { name: "Choisir les modèles affichés de Claude Code" }));
  const dialog = await screen.findByRole("dialog", { name: "Modèles Claude Code" });
  await user.click(within(dialog).getByRole("checkbox", { name: /Modèle 12/ }));
  await waitFor(() => expect((lastSetting("agents.shownModels") as { claude: string[] }).claude).toHaveLength(12));
});

it("« Peut lire les données secrètes » estampille le harnais entier, et le retire", async () => {
  const user = userEvent.setup();
  renderAnswer();
  const toggle = (await card("Claude Code")).getByRole("switch", { name: "Peut lire les données secrètes" });
  await waitFor(() => expect(toggle).toBeEnabled());
  expect(toggle).not.toBeChecked();
  await user.click(toggle);
  await waitFor(() => expect(stamps).toEqual([{ provider: "claude", model: "*" }]));
  await waitFor(() => expect(toggle).toBeChecked());
  await user.click(toggle);
  await waitFor(() => expect(stamps).toEqual([]));
});

it("un harnais dont un seul modèle est estampillé le nomme : jamais tout le harnais", async () => {
  stamps = [{ provider: "claude", model: "opus" }];
  renderAnswer();
  expect(await (await card("Claude Code")).findByText("Peut lire les données secrètes : Opus")).toBeInTheDocument();
});

it("enregistre le nommage et les pages, « Comme les conversations » par défaut", async () => {
  const user = userEvent.setup();
  renderAnswer();
  await waitFor(() => expect(chip("Pour donner un titre", "Modèle")).toHaveTextContent("Comme les conversations"));
  expect(chip("Pour donner un titre", "Raisonnement")).toBeNull();
  await waitFor(() => expect(chip("Pour vous répondre", "Modèle")).not.toBeNull());
  await pick(user, "Pour donner un titre", "Modèle", "Opus");
  await waitFor(() => expect(lastSetting("agents.titling")).toEqual({ provider: "claude", model: "opus" }));
  await pick(user, "Pour donner un titre", "Raisonnement", "Faible");
  await waitFor(() =>
    expect(lastSetting("agents.titling")).toEqual({ provider: "claude", model: "opus", effort: "low" }),
  );
  await pick(user, "Pour donner un titre", "Modèle", "Comme les conversations");
  await waitFor(() => expect(lastSetting("agents.titling")).toBeNull());

  await pick(user, "Pour vos modules", "Modèle", "Haiku");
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
  renderAnswer();
  const menu = await openChip(user, "Pour vos modules", "Modèle");
  expect(within(menu).getByRole("group", { name: "OpenCode (non installé)" })).toBeInTheDocument();
  expect(within(menu).getByRole("menuitemradio", { name: "Modèle par défaut", checked: true })).toBeInTheDocument();
});

it("s’affiche tout de suite quand la vérification des harnais ne répond jamais", async () => {
  useHarnesses.setState({ probes: {} });
  vi.mocked(probe).mockImplementation(() => new Promise(() => {}));
  void checkHarnesses();
  renderAnswer();
  for (const name of ["Claude Code", "Codex", "OpenCode"]) expect(await card(name)).toBeDefined();
  expect(screen.getByRole("button", { name: "Vérifier de nouveau les harnais" })).toBeDisabled();
});

it("sans aucun harnais, seules les cartes restent : rien à choisir sans programme", async () => {
  vi.mocked(probe).mockResolvedValue({ installed: false } as never);
  await checkHarnesses();
  renderAnswer();
  expect(await card("OpenCode")).toBeDefined();
  expect(screen.queryByText("Pour vous répondre")).toBeNull();
});
