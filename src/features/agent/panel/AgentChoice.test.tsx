import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { render } from "../socle.test-helper";

vi.mock("../harness", async (original) => ({
  ...(await original<typeof import("../harness")>()),
  listModels: vi.fn(async () => []),
  useInstalledProviders: vi.fn(() => ["claude", "codex"]),
}));
vi.mock("../../../lib/native", async (original) => ({
  ...(await original<typeof import("../../../lib/native")>()),
  invoke: vi.fn(async () => null),
}));

import { listModels, type Provider } from "../harness";
import { AgentChoice } from "./AgentChoice";
import { modelChoiceLabel, shownModelsOf, useAgentPreferences } from "./agentPreferences";

const CATALOG: Record<Provider, Array<{ id: string; name: string; efforts: string[] }>> = {
  claude: [
    { id: "opus", name: "Opus", efforts: ["low", "high", "max"] },
    { id: "sonnet", name: "Sonnet", efforts: ["low", "high"] },
    { id: "haiku", name: "Haiku", efforts: [] },
  ],
  codex: [{ id: "gpt", name: "GPT", efforts: ["low", "medium"] }],
  opencode: [],
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(listModels).mockImplementation(async (provider) => CATALOG[provider]);
  useAgentPreferences.setState({
    values: { shownModels: {}, titling: null, pageModel: null, textEditor: null },
    status: "ready",
  });
});

const menu = () => screen.getByRole("menu");
const checked = () =>
  within(menu())
    .getAllByRole("menuitemradio")
    .filter((item) => item.getAttribute("aria-checked") === "true")
    .map((item) => item.textContent);

// D-450 : une section par harnais installé, « Par défaut » puis les modèles ; le choix actuel est coché.
it("groupe les modèles par harnais et coche le modèle choisi", async () => {
  render(<AgentChoice value={{ provider: "claude", model: "sonnet" }} cwd="/tmp" onChange={() => {}} />);
  await userEvent.click(await screen.findByRole("button", { name: "Sonnet : modèle de l’agent" }));
  const groups = within(menu()).getAllByRole("group");
  expect(groups).toHaveLength(2);
  expect(groups[0]).toHaveAccessibleName("Claude Code");
  expect(groups[1]).toHaveAccessibleName("Codex");
  expect(
    within(groups[0])
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent),
  ).toEqual(["Par défaut", "Opus", "Sonnet", "Haiku"]);
  expect(checked()).toEqual(["Sonnet"]);
});

// Le harnais se déduit du modèle ; l’effort reste s’il existe pour le nouveau modèle.
it("change de harnais en choisissant un modèle, et garde l’effort s’il existe", async () => {
  const onChange = vi.fn();
  render(<AgentChoice value={{ provider: "claude", model: "opus", effort: "low" }} cwd="/tmp" onChange={onChange} />);
  await userEvent.click(await screen.findByRole("button", { name: "Opus : modèle de l’agent" }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: "GPT" }));
  expect(onChange).toHaveBeenCalledWith({ provider: "codex", model: "gpt", effort: "low" });
});

it("revient à l’effort par défaut quand le nouveau modèle n’a pas ce niveau", async () => {
  const onChange = vi.fn();
  render(<AgentChoice value={{ provider: "claude", model: "opus", effort: "max" }} cwd="/tmp" onChange={onChange} />);
  await userEvent.click(await screen.findByRole("button", { name: "Opus : modèle de l’agent" }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: "Sonnet" }));
  expect(onChange).toHaveBeenCalledWith({ provider: "claude", model: "sonnet" });
});

// Pastille d’effort : la valeur seule, « Effort par défaut » au défaut ; absente pour un modèle à un seul niveau.
it("montre l’effort en valeur seule et le change dans son menu", async () => {
  const onChange = vi.fn();
  const { rerender } = render(
    <AgentChoice value={{ provider: "claude", model: "opus" }} cwd="/tmp" onChange={onChange} />,
  );
  await userEvent.click(await screen.findByRole("button", { name: "Raisonnement par défaut : raisonnement" }));
  expect(
    within(menu())
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent),
  ).toEqual(["Par défaut", "Faible", "Élevé", "Maximal"]);
  await userEvent.click(screen.getByRole("menuitemradio", { name: "Élevé" }));
  expect(onChange).toHaveBeenCalledWith({ provider: "claude", model: "opus", effort: "high" });
  rerender(<AgentChoice value={{ provider: "claude", model: "haiku" }} cwd="/tmp" onChange={onChange} />);
  expect(await screen.findByRole("button", { name: "Haiku : modèle de l’agent" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /: raisonnement$/ })).toBeNull();
});

// Le modèle par défaut d’un harnais porte le nom du harnais.
it("nomme le modèle par défaut d’après son harnais", async () => {
  render(<AgentChoice value={{ provider: "codex" }} cwd="/tmp" onChange={() => {}} />);
  expect(await screen.findByRole("button", { name: "Codex : modèle de l’agent" })).toBeInTheDocument();
});

// Harnais fixé : sa section seule, puis une ligne inactive par autre harnais, avec la raison.
it("garde les autres harnais visibles et inactifs quand le harnais est fixé", async () => {
  const onChange = vi.fn();
  render(<AgentChoice value={{ provider: "claude" }} cwd="/tmp" providerLocked onChange={onChange} />);
  await userEvent.click(await screen.findByRole("button", { name: "Claude Code : modèle de l’agent" }));
  expect(within(menu()).queryByRole("menuitemradio", { name: "GPT" })).toBeNull();
  const codex = screen.getByRole("menuitem", { name: /Codex/ });
  expect(codex).toHaveAttribute("aria-disabled", "true");
  expect(codex).toHaveTextContent("Nouvelle conversation pour changer de harnais.");
  await userEvent.click(codex);
  expect(onChange).not.toHaveBeenCalled();
});

it("ouvre le choix des modèles affichés depuis le pied du menu", async () => {
  const onChooseShown = vi.fn();
  render(<AgentChoice value={{ provider: "claude" }} cwd="/tmp" onChange={() => {}} onChooseShown={onChooseShown} />);
  await userEvent.click(await screen.findByRole("button", { name: "Claude Code : modèle de l’agent" }));
  await userEvent.click(screen.getByRole("menuitem", { name: "Choisir les modèles affichés…" }));
  expect(onChooseShown).toHaveBeenCalled();
});

// Les modèles masqués ne sont plus proposés, sauf celui déjà choisi, comme dans OneApp.
it("ne propose que les modèles affichés, plus le modèle déjà choisi", async () => {
  useAgentPreferences.setState({
    values: { shownModels: { claude: ["opus"] }, titling: null, pageModel: null, textEditor: null },
    status: "ready",
  });
  render(<AgentChoice value={{ provider: "claude", model: "haiku" }} cwd="/tmp" onChange={() => {}} />);
  await userEvent.click(await screen.findByRole("button", { name: "Haiku : modèle de l’agent" }));
  const [claude] = within(menu()).getAllByRole("group");
  expect(
    within(claude)
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent),
  ).toEqual(["Par défaut", "Opus", "Haiku"]);
});

// Une lecture du catalogue qui échoue se dit dans la section, au lieu d’une liste vide sans raison.
it("dit pourquoi la liste des modèles est vide quand sa lecture échoue", async () => {
  vi.mocked(listModels).mockImplementation(async (provider) => {
    if (provider === "codex") throw new Error("Codex ne répond pas.");
    return CATALOG[provider];
  });
  render(<AgentChoice value={{ provider: "claude" }} cwd="/tmp" onChange={() => {}} />);
  await userEvent.click(await screen.findByRole("button", { name: "Claude Code : modèle de l’agent" }));
  expect(await screen.findByText(/Liste des modèles indisponible : Codex ne répond pas\./)).toBeInTheDocument();
});

// Des modèles affichés qui n’existent plus (identifiants changés par le harnais) ne vident pas la liste.
it("propose tous les modèles quand aucun modèle affiché n’existe plus", () => {
  const models = [
    { id: "opencode/big-pickle", name: "Big Pickle", efforts: [] },
    { id: "opencode/beam-free", name: "Beam Free", efforts: [] },
  ];
  expect(shownModelsOf(models, ["big-pickle"]).map((model) => model.id)).toEqual([
    "opencode/big-pickle",
    "opencode/beam-free",
  ]);
  expect(shownModelsOf(models, ["opencode/beam-free"]).map((model) => model.id)).toEqual(["opencode/beam-free"]);
  expect(shownModelsOf(models, [])).toEqual([]);
});

// Liste réelle de Claude Code 2.1.355 (réduite) : l’alias, la version exacte qu’il lance, l’autre version, une ancienne.
const CLAUDE = [
  { id: "opus", name: "Opus 5.6", efforts: [], alias: true, resolved: "claude-opus-5-6" },
  { id: "claude-opus-5-6", name: "Opus 5.6", efforts: [], resolved: "claude-opus-5-6" },
  { id: "claude-opus-5-5", name: "Opus 5.5", efforts: [], resolved: "claude-opus-5-5" },
  { id: "claude-opus-4-8", name: "Opus 4.8", efforts: [], resolved: "claude-opus-4-8", older: true },
];

it("montre la version de l’alias et propose les versions exactes", async () => {
  vi.mocked(listModels).mockImplementation(async (provider) => (provider === "claude" ? CLAUDE : []));
  const onChange = vi.fn();
  render(<AgentChoice value={{ provider: "claude", model: "opus" }} cwd="/tmp" onChange={onChange} />);
  await userEvent.click(await screen.findByRole("button", { name: "Opus 5.6 : modèle de l’agent" }));
  expect(
    within(within(menu()).getAllByRole("group")[0])
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent),
  ).toEqual(["Par défaut", "Opus 5.6 (dernière version)", "Opus 5.6", "Opus 5.5"]);
  expect(checked()).toEqual(["Opus 5.6 (dernière version)"]);
  await userEvent.click(within(menu()).getByRole("menuitemradio", { name: "Opus 5.5" }));
  expect(onChange).toHaveBeenCalledWith({ provider: "claude", model: "claude-opus-5-5" });
});

it("montre la version que la conversation a lancée, pas celle de la liste", async () => {
  vi.mocked(listModels).mockImplementation(async (provider) => (provider === "claude" ? CLAUDE : []));
  render(
    <AgentChoice
      value={{ provider: "claude", model: "opus" }}
      launched={{ provider: "claude", asked: "opus", model: "claude-opus-5-5" }}
      cwd="/tmp"
      onChange={() => {}}
    />,
  );
  expect(await screen.findByRole("button", { name: "Opus 5.5 : modèle de l’agent" })).toBeInTheDocument();
});

it("garde « Opus » pendant la lecture de la liste, sans inventer de version", async () => {
  vi.mocked(listModels).mockImplementation(() => new Promise(() => {}));
  render(<AgentChoice value={{ provider: "claude", model: "opus" }} cwd="/tmp" onChange={() => {}} />);
  await userEvent.click(screen.getByRole("button", { name: "Opus : modèle de l’agent" }));
  expect(within(menu()).getByRole("menuitemradio", { name: "Sonnet" })).toBeInTheDocument();
});

it("nomme le modèle d’une conversation d’après ce que le harnais a lancé", () => {
  const opus = { provider: "claude" as const, model: "opus" };
  const ran = { provider: "claude" as const, asked: "opus", model: "claude-opus-5-5" };
  expect(modelChoiceLabel(opus, CLAUDE, ran)).toBe("Opus 5.5");
  // Rien de déclaré (conversation d’avant) : l’alias, jamais la version d’aujourd’hui.
  expect(modelChoiceLabel(opus, CLAUDE)).toBe("Opus");
  // Le choix a changé depuis : l’ancienne version ne vaut plus.
  expect(modelChoiceLabel({ provider: "claude", model: "claude-opus-5-6" }, CLAUDE, ran)).toBe("Opus 5.6");
  expect(modelChoiceLabel({ provider: "codex", model: "opus" }, CLAUDE, ran)).toBe("Opus");
  // Modèle par défaut du compte, et modèle absent de la liste : son identifiant.
  expect(modelChoiceLabel({ provider: "claude" }, CLAUDE, { provider: "claude", model: "claude-opus-5-6" })).toBe(
    "Claude Code · Opus 5.6",
  );
  expect(modelChoiceLabel(opus, CLAUDE, { ...ran, model: "claude-opus-6" })).toBe("claude-opus-6");
});
