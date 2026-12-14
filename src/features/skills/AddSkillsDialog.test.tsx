import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { SocleProvider } from "socle-ui";
import { invoke, onNativeEvent } from "../../lib/native";
import { AddSkillsDialog } from "./AddSkillsDialog";
import { type ApmStatus, useApm } from "./apm";

const never = () => new Promise(() => {});
let calls: Array<{ command: string; args: Record<string, unknown> }>;
let replies: Record<string, (args: Record<string, unknown>) => unknown>;

const status = (installed: boolean): ApmStatus => ({
  installed,
  version: installed ? "0.40.1" : null,
  uv: true,
  tokens: {
    github: { label: "GitHub", saved: false, createUrl: "https://github.com/settings/personal-access-tokens/new" },
    gitlab: { label: "GitLab", saved: false, createUrl: "https://gitlab.com/-/user_settings/personal_access_tokens" },
    ado: { label: "Azure DevOps", saved: false, createUrl: "https://dev.azure.com" },
  },
  updates: { pending: [], kept: [], checkedAt: null },
});

const marketplaces = {
  installed: true,
  marketplaces: [
    {
      name: "anthropic-agent-skills",
      url: "https://github.com/anthropics/skills",
      plugins: [
        {
          name: "document-skills",
          description: "Documents Office et PDF",
          skills: ["pdf", "docx"],
          install: "document-skills@anthropic-agent-skills",
        },
      ],
    },
  ],
};

const renderDialog = () =>
  render(
    <SocleProvider>
      <AddSkillsDialog onClose={() => {}} />
    </SocleProvider>,
  );

beforeEach(() => {
  calls = [];
  replies = {};
  useApm.setState({
    status: undefined,
    marketplaces: undefined,
    failure: undefined,
    marketplacesFailure: undefined,
    checking: false,
  });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    const reply = replies[command];
    if (!reply) throw new Error(`Commande inattendue : ${command}`);
    return reply(args);
  });
});

it("s’ouvre tout de suite quand APM ne répond jamais", async () => {
  replies["skillsApm.status"] = never;
  renderDialog();
  const dialog = await screen.findByRole("dialog", { name: "Ajouter des skills" });
  expect(within(dialog).getByText("Lecture d’APM…")).toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "Fermer" })).toBeEnabled();
  expect(within(dialog).queryByRole("radiogroup")).toBeNull();
});

it("montre l’erreur quand APM est injoignable, jamais une liste vide", async () => {
  replies["skillsApm.status"] = () => {
    throw new Error("APM ne répond pas");
  };
  renderDialog();
  expect(await screen.findByText("APM ne répond pas")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Réessayer" })).toBeInTheDocument();
});

it("installe APM d’un clic quand il manque", async () => {
  const user = userEvent.setup();
  let installed = false;
  replies["skillsApm.status"] = () => status(installed);
  replies["skillsApm.setup"] = () => {
    installed = true;
    return { installed };
  };
  replies["skillsApm.marketplaces"] = () => marketplaces;
  renderDialog();
  await user.click(await screen.findByRole("button", { name: "Installer APM pour Alfred seulement" }));
  expect(await screen.findByText("APM est installé")).toBeInTheDocument();
  expect(calls.some((call) => call.command === "skillsApm.setup")).toBe(true);
  expect(await screen.findByRole("radiogroup", { name: "Source des skills" })).toBeInTheDocument();
});

it("annule une installation d’APM qui ne répond jamais : la fenêtre redevient fermable", async () => {
  const user = userEvent.setup();
  let reject: (error: unknown) => void = () => {};
  replies["skillsApm.status"] = () => status(false);
  replies["skillsApm.setup"] = () =>
    new Promise((_, fail) => {
      reject = fail;
    });
  replies["skillsApm.cancel"] = () => {
    reject({
      message: "Annulé : APM a été arrêté. Rien n’a changé dans l’espace de travail.",
      detail: { cancelled: true },
    });
    return { stopped: 1 };
  };
  renderDialog();
  await user.click(await screen.findByRole("button", { name: "Installer APM pour Alfred seulement" }));
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByRole("button", { name: "Fermer" })).toBeDisabled();
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
  expect(await screen.findByText("Annulé")).toBeInTheDocument();
  expect(calls.some((call) => call.command === "skillsApm.cancel")).toBe(true);
  expect(within(dialog).getByRole("button", { name: "Fermer" })).toBeEnabled();
  expect(within(dialog).queryByRole("button", { name: "Annuler" })).not.toBeInTheDocument();
});

it("prend l’APM du poste par son chemin, puis dit lequel sert", async () => {
  const user = userEvent.setup();
  let path: string | null = null;
  replies["skillsApm.status"] = () => ({
    ...status(path !== null),
    path,
    origin: path ? "configured" : null,
  });
  replies["skillsApm.setPath"] = (args) => {
    path = String(args.path);
    return { saved: true };
  };
  replies["skillsApm.marketplaces"] = () => marketplaces;
  renderDialog();
  await user.type(await screen.findByRole("textbox", { name: /Chemin d’APM/ }), "C:\\outils\\apm.exe");
  await user.click(screen.getByRole("button", { name: "Utiliser cet APM" }));
  expect(await screen.findByText("APM 0.40.1 · chemin réglé · C:\\outils\\apm.exe")).toBeInTheDocument();
  expect(calls.find((call) => call.command === "skillsApm.setPath")?.args).toEqual({ path: "C:\\outils\\apm.exe" });
});

it("dit qu’un APM trop ancien doit être mis à jour", async () => {
  replies["skillsApm.status"] = () => ({
    ...status(true),
    version: "0.30.0",
    tooOld: true,
    minimum: "0.40.0",
    origin: "desk",
    path: "/usr/local/bin/apm",
  });
  replies["skillsApm.marketplaces"] = () => marketplaces;
  renderDialog();
  expect(await screen.findByText("APM trop ancien")).toBeInTheDocument();
  expect(screen.getByText("APM 0.30.0 · APM de ce poste · /usr/local/bin/apm")).toBeInTheDocument();
});

it("garde le choix de la source quand les marketplaces ne répondent jamais", async () => {
  const user = userEvent.setup();
  replies["skillsApm.status"] = () => status(true);
  replies["skillsApm.marketplaces"] = never;
  replies["skillsApm.install"] = () => ({ skills: ["pptx"], hidden: [] });
  renderDialog();
  expect(await screen.findByText("Lecture des marketplaces…")).toBeInTheDocument();
  await user.click(screen.getByRole("radio", { name: "Adresse d’un dépôt" }));
  await user.type(screen.getByRole("textbox", { name: /Adresse du dépôt/ }), "anthropics/skills");
  await user.type(screen.getByRole("textbox", { name: /Skills à prendre/ }), "pptx");
  await user.click(screen.getByRole("button", { name: "Installer" }));
  expect(await screen.findByText("pptx installé")).toBeInTheDocument();
  expect(calls.find((call) => call.command === "skillsApm.install")?.args).toEqual({
    source: "anthropics/skills",
    skills: ["pptx"],
  });
});

it("installe un skill d’un marketplace et montre le résultat du scan", async () => {
  const user = userEvent.setup();
  replies["skillsApm.status"] = () => status(true);
  replies["skillsApm.marketplaces"] = () => marketplaces;
  replies["skillsApm.install"] = () => ({ skills: ["pdf"], hidden: [] });
  renderDialog();
  const list = await screen.findByRole("grid", { name: /Skills de anthropic-agent-skills/ });
  expect(within(list).getAllByRole("row")).toHaveLength(2);
  await user.click(within(list).getByRole("row", { name: "pdf" }));
  await user.click(screen.getByRole("button", { name: "Installer 1 skill" }));
  expect(await screen.findByText("pdf installé")).toBeInTheDocument();
  expect(screen.getByText(/Le scan de sécurité d’APM n’a rien trouvé/)).toBeInTheDocument();
  expect(calls.find((call) => call.command === "skillsApm.install")?.args).toEqual({
    source: "document-skills@anthropic-agent-skills",
    skills: ["pdf"],
  });
});

it("dit qu’un skill est refusé par le scan de sécurité", async () => {
  const user = userEvent.setup();
  replies["skillsApm.status"] = () => status(true);
  replies["skillsApm.marketplaces"] = () => marketplaces;
  replies["skillsApm.install"] = () => {
    throw Object.assign(new Error("hidden characters detected"), { detail: { scan: true } });
  };
  renderDialog();
  const list = await screen.findByRole("grid", { name: /Skills de/ });
  await user.click(within(list).getByRole("row", { name: "docx" }));
  await user.click(screen.getByRole("button", { name: "Installer 1 skill" }));
  expect(await screen.findByText("Refusé par le scan de sécurité")).toBeInTheDocument();
});

it("teste le jeton d’un dépôt privé avant de le garder", async () => {
  const user = userEvent.setup();
  replies["skillsApm.status"] = () => status(true);
  replies["skillsApm.marketplaces"] = () => marketplaces;
  replies["skillsApm.setToken"] = () => {
    throw new Error("GitHub refuse ce jeton (401)");
  };
  renderDialog();
  await screen.findByRole("grid", { name: /Skills de/ });
  await user.type(screen.getByLabelText(/^Jeton/), "mauvais");
  await user.click(screen.getByRole("button", { name: "Tester et enregistrer" }));
  expect(await screen.findByText("GitHub refuse ce jeton (401)")).toBeInTheDocument();
  await waitFor(() =>
    expect(calls.find((call) => call.command === "skillsApm.setToken")?.args).toEqual({
      host: "github",
      token: "mauvais",
    }),
  );
});
