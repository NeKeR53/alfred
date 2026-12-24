/** Réglages › Comptes : une ligne par compte ou clé, ceux à réparer d’abord, la réparation sous la ligne. */
import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke, onNativeEvent, openExternal } from "../../../lib/native";
import { useShell } from "../../../shell/store";
import type { ClientInstanceItem, ClientItem } from "../../clients/api";
import { useSkills } from "../../skills/store";
import { renderSections } from "../../space/sections.test-helper";
import type { VaultEntry } from "../../vault/api";
import { type Accounts, useModules } from "../store";
import { useAccountsRubric } from "./AccountsRubric";
import { accountsToFix } from "./accountRows";
import { useModulesPage } from "./open";

// jsdom n’implémente pas les modales natives.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const KEY = "cle-secrete-1234";
let calls: Array<{ command: string; args: Record<string, unknown> }>;
let replies: Record<string, (args: Record<string, unknown>) => unknown>;

const instance = (id: string, label: string, more: Partial<ClientInstanceItem> = {}): ClientInstanceItem => ({
  id,
  label,
  method: "token",
  default: id === "a",
  status: "ready",
  hasSecret: true,
  connected: null,
  problem: null,
  validation: null,
  effectiveUrl: "https://service.example",
  authType: "bearer",
  secret: `cle-${id}`,
  ...more,
});
const client = (id: string, label: string, instances: ClientInstanceItem[], more: Partial<ClientItem> = {}) =>
  ({
    id,
    label,
    baseUrl: "https://service.example",
    methods: [],
    instances,
    simple: false,
    status: instances.find((one) => one.status !== "ready")?.status ?? "ready",
    hasSecret: true,
    connected: null,
    usedBy: [],
    problem: null,
    validation: null,
    ...more,
  }) as ClientItem;
const entry = (id: string, label: string, more: Partial<VaultEntry> = {}): VaultEntry => ({
  id,
  label,
  kind: "token",
  meta: {},
  updatedAt: "",
  hasSecret: true,
  ...more,
});
const accounts = (clients: ClientItem[], vault: VaultEntry[] = []): Accounts => ({
  clients: { clients, needs: [], redirectUri: null },
  vault,
});

/** Google perso va bien ; celui du travail n’a plus sa clé ; Agenda attend une connexion ; une clé seule. */
const usual = () =>
  accounts(
    [
      client("google", "Google", [
        instance("a", "Perso", { lastTest: { ok: true, message: "", testedAt: new Date().toISOString() } }),
        instance("b", "Travail", { status: "missingSecret", hasSecret: false }),
      ]),
      client("agenda", "Agenda", [instance("c", "École", { status: "toConnect", authType: "oauth2" })]),
    ],
    [entry("cle-a", "Google — Perso"), entry("cle-ia", "Service d’IA")],
  );

beforeEach(() => {
  calls = [];
  replies = {
    "clients.list": () => useModules.getState().accounts?.clients,
    "clients.test": () => ({ ok: true, status: 200, durationMs: 84, message: "" }),
    "clients.connect": () => ({ authorizationUrl: "https://service.example/ouvrir" }),
    "vault.save": () => entry("cle-b", "Google — Travail"),
    "skills.list": () => ({
      space: [{ name: "telegram", dir: "/espace/skills/telegram", path: "", active: true, inSpace: true }],
      local: [
        { name: "notes", dir: "/poste/notes", path: "", active: false, inSpace: false, folder: "~/.claude/skills" },
      ],
    }),
  };
  useShell.setState({ snapshot: { path: "/espace", modules: [], sections: [], pages: [] } as never });
  useModulesPage.setState({ tab: "accounts", accounts: null });
  useModules.setState({ accounts: usual(), failures: {} });
  vi.mocked(onNativeEvent).mockReturnValue(() => {});
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    return replies[command]?.(args) ?? null;
  });
});

const show = () => renderSections(useAccountsRubric, "Comptes");
const args = (command: string) => calls.filter((call) => call.command === command).map((call) => call.args);
const rows = () => [...document.querySelectorAll<HTMLElement>("[data-setting]")];
const row = (text: string) => rows().find((one) => one.textContent?.includes(text)) as HTMLElement;

it("met à réparer d’abord, dit où en est chaque compte, et le menu en compte autant", () => {
  show();
  expect(rows().map((one) => one.dataset.setting)).toEqual([
    "client:google#b",
    "client:agenda#c",
    "client:google#a",
    "vault:cle-ia",
  ]);
  expect(row("Travail")).toHaveTextContent("Sa clé manque sur cet ordinateur");
  expect(row("Perso")).toHaveTextContent("Vérifié aujourd’hui");
  expect(accountsToFix(usual())).toBe(2);
  // Aucun service n’est appelé avant un geste.
  expect(args("clients.test")).toEqual([]);
});

it("une clé manquante se redonne sous sa ligne : Alfred la garde, puis essaie le compte", async () => {
  const user = userEvent.setup();
  show();
  const line = row("Travail");
  await user.type(within(line).getByLabelText("Clé de Google Travail", { selector: "input" }), KEY);
  await user.click(within(line).getByRole("button", { name: "Garder et essayer" }));
  await waitFor(() => expect(args("clients.test")).toEqual([{ id: "google", instance: "b" }]));
  expect(args("vault.save")).toEqual([
    { id: "cle-b", label: "Google — Travail", kind: "token", meta: {}, secrets: { value: KEY } },
  ]);
  // La clé ne reste nulle part dans la page.
  expect(document.body.innerHTML).not.toContain(KEY);
});

it("une clé refusée le dit sous le champ, et se corrige aussitôt", async () => {
  const user = userEvent.setup();
  replies["clients.test"] = () => ({ ok: false, status: 401, durationMs: 40, message: "401", reason: "refused" });
  show();
  const line = row("Travail");
  await user.type(within(line).getByLabelText("Clé de Google Travail", { selector: "input" }), KEY);
  await user.click(within(line).getByRole("button", { name: "Garder et essayer" }));
  expect(await within(line).findByText("La clé n’est plus acceptée")).toBeInTheDocument();
  expect(within(line).getByLabelText("Clé de Google Travail", { selector: "input" })).toBeEnabled();
});

it("« Tester » dit en combien de temps le compte répond, ou qu’il se tait, sur sa ligne", async () => {
  const user = userEvent.setup();
  show();
  await user.click(within(row("Perso")).getByRole("button", { name: "Tester" }));
  expect(await within(row("Perso")).findByText("Répond en 84 ms")).toBeInTheDocument();
  replies["clients.test"] = () => ({ ok: false, status: null, durationMs: 9000, message: "", reason: "unreachable" });
  await user.click(within(row("Perso")).getByRole("button", { name: "Tester" }));
  expect(await within(row("Perso")).findByText("Ne répond pas")).toBeInTheDocument();
});

it("change une clé qui marche encore, et y renonce", async () => {
  const user = userEvent.setup();
  show();
  await user.click(within(row("Perso")).getByRole("button", { name: "Changer la clé" }));
  const field = within(row("Perso")).getByLabelText("Clé de Google Perso", { selector: "input" });
  await waitFor(() => expect(field).toHaveFocus());
  await user.click(within(row("Perso")).getByRole("button", { name: "Annuler" }));
  expect(within(row("Perso")).queryByLabelText("Clé de Google Perso", { selector: "input" })).toBeNull();
  expect(args("vault.save")).toEqual([]);
});

it("un compte à connecter ouvre le navigateur", async () => {
  const user = userEvent.setup();
  show();
  await user.click(within(row("École")).getByRole("button", { name: /Agenda/ }));
  await waitFor(() => expect(openExternal).toHaveBeenCalledWith("https://service.example/ouvrir"));
  expect(args("clients.connect")).toEqual([{ id: "agenda", instance: "c" }]);
});

it("supprime une clé après une question", async () => {
  const user = userEvent.setup();
  show();
  const line = row("Service d’IA");
  const direct = within(line).queryByRole("button", { name: "Supprimer" });
  if (direct) await user.click(direct);
  else {
    await user.click(within(line).getByRole("button", { name: "Plus d'actions" }));
    await user.click(await screen.findByRole("menuitem", { name: "Supprimer" }));
  }
  const question = await screen.findByRole("alertdialog");
  expect(args("vault.delete")).toEqual([]);
  await user.click(within(question).getByRole("button", { name: "Supprimer" }));
  await waitFor(() => expect(args("vault.delete")).toEqual([{ id: "cle-ia" }]));
});

const ofSkill = (found = true) =>
  entry("cle-tg", "Bot Telegram", {
    owner: { kind: "skill", name: "telegram", dir: "/espace/skills/telegram", found },
  });
const action = async (user: ReturnType<typeof userEvent.setup>, line: HTMLElement, name: string) => {
  const direct = within(line).queryByRole("button", { name });
  if (direct) return user.click(direct);
  await user.click(within(line).getByRole("button", { name: "Plus d'actions" }));
  await user.click(await screen.findByRole("menuitem", { name }));
};
const choose = async (user: ReturnType<typeof userEvent.setup>, dialog: HTMLElement, name: RegExp) => {
  await user.click(within(dialog).getByRole("button", { name: /Afficher les choix.*/ }));
  await user.click(await screen.findByRole("option", { name }));
};

it("donne la clé d’un compte à un skill : la fenêtre dit d’abord ce que le compte y perd, sans recoller la clé", async () => {
  const user = userEvent.setup();
  show();
  await action(user, row("Perso"), "Donner la clé à un skill");
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).queryByText(/plus de clé/)).toBeNull();
  await choose(user, dialog, /telegram/);
  expect(await within(dialog).findByText("Google Perso : plus de clé")).toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() =>
    expect(args("vault.save")).toEqual([
      {
        id: "cle-a",
        label: "Google — Perso",
        kind: "token",
        meta: {},
        secrets: {},
        owner: { kind: "skill", dir: "/espace/skills/telegram" },
        take: true,
      },
    ]),
  );
});

it("la clé d’un skill dit à qui elle est ; la modifier ne change pas son propriétaire, la rendre le dit", async () => {
  const user = userEvent.setup();
  useModules.setState({ accounts: accounts([], [ofSkill()]) });
  show();
  expect(row("Bot Telegram")).toHaveTextContent("Skill « telegram »");
  expect(accountsToFix(accounts([], [ofSkill()]))).toBe(0);
  await action(user, row("Bot Telegram"), "Modifier…");
  let dialog = await screen.findByRole("dialog");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(args("vault.save")).toHaveLength(1));
  expect(args("vault.save")[0]).not.toHaveProperty("owner");

  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await action(user, row("Bot Telegram"), "Modifier…");
  dialog = await screen.findByRole("dialog");
  await choose(user, dialog, /^Aucun$/);
  expect(await within(dialog).findByText("Le skill « telegram » n’aura plus cette clé")).toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(args("vault.save")[1]).toMatchObject({ owner: null, take: true }));
});

it("un skill disparu ou remplacé est à réparer, et se relie à nouveau", async () => {
  const user = userEvent.setup();
  useModules.setState({ accounts: accounts([], [ofSkill(false)]) });
  show();
  const line = row("Bot Telegram");
  expect(line).toHaveTextContent("Le skill « telegram » n’est plus là, ou un autre a pris sa place");
  await user.click(within(line).getByRole("button", { name: "Compléter" }));
  await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() =>
    expect(args("vault.save")[0]).toMatchObject({
      owner: { kind: "skill", dir: "/espace/skills/telegram" },
      take: true,
    }),
  );
});

it("des skills qui ne répondent jamais n’empêchent pas de garder une clé", async () => {
  const user = userEvent.setup();
  replies["skills.list"] = () => new Promise(() => {});
  useSkills.setState({ list: undefined, failure: undefined });
  show();
  await action(user, row("Service d’IA"), "Modifier…");
  const dialog = await screen.findByRole("dialog");
  await user.type(within(dialog).getByLabelText(/^Valeur/, { selector: "input" }), KEY);
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(args("vault.save")[0]).toMatchObject({ id: "cle-ia", secrets: { value: KEY } }));
});

it("le compte demandé depuis un module passe devant", () => {
  useModulesPage.setState({ accounts: "vault:cle-ia" });
  show();
  expect(rows()[0]?.dataset.setting).toBe("vault:cle-ia");
});

it("aucun compte propose d’en ajouter un ; une lecture en échec le dit, une lecture sans fin attend", () => {
  useModules.setState({ accounts: accounts([]) });
  const first = show();
  expect(screen.getByRole("button", { name: "En ajouter un" })).toBeVisible();
  first.unmount();
  act(() => useModules.setState({ accounts: undefined, failures: { accounts: "coffre illisible" } }));
  const second = show();
  expect(screen.getByText("coffre illisible")).toBeVisible();
  expect(screen.queryByRole("button", { name: "En ajouter un" })).toBeNull();
  second.unmount();
  act(() => useModules.setState({ failures: {} }));
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  show();
  expect(screen.getByRole("heading", { name: "Comptes" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "En ajouter un" })).toBeNull();
});
