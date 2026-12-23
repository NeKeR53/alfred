import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke, onNativeEvent, openExternal } from "../../lib/native";
import type { ModuleSummary, Snapshot } from "../../lib/types";
import { useNotifications } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { useAccountsRubric } from "../modules/page/AccountsRubric";
import { useModulesPage } from "../modules/page/open";
import { useModules } from "../modules/store";
import { renderSections } from "../space/sections.test-helper";
import type { VaultEntry } from "../vault/api";
import type {
  AuthType,
  ClientConfig,
  ClientInstanceConfig,
  ClientInstanceItem,
  ClientItem,
  ClientNeedItem,
  ClientValidation,
} from "./api";

/**
 * Un compte s’ajoute, se connecte, se relit et se change depuis Réglages › Comptes. Le service vient de son module : on
 * ne donne que son compte. Ces parcours passent par la vraie rubrique et par la vraie fenêtre.
 */
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

// jsdom n’implémente pas les modales natives.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const REDIRECT = "http://127.0.0.1:14731/oauth/callback";
const AUTHORIZE = "https://sso.exemple.com/authorize?state=abc";

/** Faux backend : clients de l’espace, coffre du poste et demandes des modules. */
let needs: ClientNeedItem[];
let vault: VaultEntry[];
let calls: Array<{ command: string; args: Record<string, unknown> }>;
/** Clients créés ou modifiés hors des Réglages : identifiant → ce qui reste à valider. */
let pending: Record<string, ClientValidation>;
const listeners = new Map<string, (payload: unknown) => void>();

function entry(id: string, label: string, kind: VaultEntry["kind"], extra: Partial<VaultEntry> = {}): VaultEntry {
  return { id, label, kind, meta: {}, updatedAt: "2026-11-12T09:00:00Z", hasSecret: true, ...extra };
}

type Stored = ClientConfig & { instances?: ClientInstanceConfig[] };

/** État d’une instance, calculé comme le backend pour les cas du parcours. */
function instanceState(type: AuthType, secretId: string | undefined, pendingKey: string) {
  const secret = vault.find((item) => item.id === secretId);
  const oauth = type === "oauth2";
  const hasSecret = type === "none" || Boolean(secret && (secret.hasSecret || oauth));
  const connected = oauth ? Boolean(secret?.connected) : null;
  const validation: ClientValidation | null =
    type === "none"
      ? null
      : (pending[pendingKey] ?? { validated: true, everValidated: true, changes: [], fingerprint: {} });
  const status: ClientInstanceItem["status"] =
    validation?.validated === false
      ? "toValidate"
      : !hasSecret
        ? "missingSecret"
        : connected === false
          ? "toConnect"
          : "ready";
  return { hasSecret, connected, validation, status };
}

/** Reproduit le calcul d’état du backend pour les cas du parcours. */
function describe(config: Stored): ClientItem {
  const usedBy = needs
    .filter((need) => need.client === config.id)
    .map((need) => ({ key: need.key, module: need.module, moduleName: need.moduleName, label: need.label }));
  if (config.auth) {
    const { secret, ...method } = config.auth;
    const state = instanceState(config.auth.type, secret, config.id);
    const instance: ClientInstanceItem = {
      id: "default",
      label: "Principale",
      method: "default",
      secret,
      default: true,
      ...state,
      problem: null,
      effectiveUrl: config.baseUrl,
      authType: config.auth.type,
    };
    return {
      ...config,
      methods: [{ id: "default", ...method }],
      instances: [instance],
      simple: true,
      ...state,
      usedBy,
      problem: null,
    };
  }
  const methods = config.methods ?? [];
  const instances: ClientInstanceItem[] = (config.instances ?? []).map((instance, index) => {
    const type = methods.find((method) => method.id === instance.method)?.type ?? "none";
    return {
      ...instance,
      default: index === 0,
      ...instanceState(type, instance.secret, `${config.id}#${instance.id}`),
      problem: null,
      effectiveUrl: instance.url ?? config.baseUrl,
      authType: type,
    };
  });
  const order: ClientItem["status"][] = ["invalid", "toValidate", "missingSecret", "toConnect", "ready"];
  const status =
    instances.length === 0
      ? "noInstance"
      : (order.find((known) => instances.some((instance) => instance.status === known)) ?? "ready");
  const waiting = instances.filter((instance) => instance.validation?.validated === false);
  return {
    ...config,
    methods,
    instances,
    simple: false,
    status,
    hasSecret: false,
    connected: null,
    usedBy,
    problem: null,
    validation:
      waiting.length === 0
        ? null
        : {
            validated: false,
            everValidated: true,
            changes: waiting.flatMap((instance) =>
              (instance.validation?.changes ?? []).map((change) => ({
                ...change,
                instance: instance.id,
                instanceLabel: instance.label,
              })),
            ),
            fingerprint: null,
            fingerprints: Object.fromEntries(
              waiting.map((instance) => [instance.id, instance.validation?.fingerprint ?? {}]),
            ),
          },
  };
}

/** Clients enregistrés, tels que le fichier les décrit. */
let stored: Stored[];

beforeEach(() => {
  stored = [];
  needs = [];
  vault = [];
  calls = [];
  pending = {};
  listeners.clear();
  useNotifications.getState().clear();
  vi.mocked(openExternal).mockResolvedValue(undefined);
  vi.mocked(onNativeEvent).mockImplementation((name, handler) => {
    listeners.set(name, handler);
    return () => listeners.delete(name);
  });
  vi.mocked(invoke).mockImplementation(async (command, args = {}) => {
    calls.push({ command, args });
    switch (command) {
      case "clients.list":
        return {
          clients: stored.map((client) => describe(client)),
          needs: needs.map((need) => ({ ...need })),
          redirectUri: REDIRECT,
        };
      case "vault.list":
        return vault.map((item) => ({ ...item }));
      case "vault.save": {
        const input = args as unknown as VaultEntry & { secrets: Record<string, string> };
        const saved = entry(
          input.id ?? input.label.toLowerCase().replace(/[^a-z0-9]+/g, "-"),
          input.label,
          input.kind,
          {
            meta: input.meta,
          },
        );
        vault = [...vault.filter((item) => item.id !== saved.id), saved];
        return saved;
      }
      case "clients.save": {
        const config = (args as { client: ClientConfig }).client;
        const previous = stored.find((client) => client.id === config.id);
        // Comme le backend : la forme à plusieurs instances garde les instances du fichier.
        const next: Stored = config.methods ? { ...config, instances: previous?.instances ?? [] } : config;
        stored = [...stored.filter((client) => client.id !== config.id), next];
        return describe(next);
      }
      case "clients.saveInstance": {
        const { client, instance, create } = args as {
          client: string;
          instance: ClientInstanceConfig;
          create: boolean;
        };
        const owner = stored.find((known) => known.id === client) as Stored;
        // Le compte d’un service à une seule adresse : son entrée du coffre rejoint l’authentification.
        if (owner.auth) {
          owner.auth = { ...owner.auth, secret: instance.secret };
          delete pending[client];
          return describe(owner);
        }
        const instances = owner.instances ?? [];
        owner.instances = create
          ? [...instances, instance]
          : instances.map((known) => (known.id === instance.id ? instance : known));
        delete pending[`${client}#${instance.id}`];
        return describe(owner);
      }
      case "clients.deleteInstance": {
        const { client, instance } = args as { client: string; instance: string };
        const owner = stored.find((known) => known.id === client) as Stored;
        owner.instances = (owner.instances ?? []).filter((known) => known.id !== instance);
        return describe(owner);
      }
      case "clients.defaultInstance": {
        const { client, instance } = args as { client: string; instance: string };
        const owner = stored.find((known) => known.id === client) as Stored;
        const instances = owner.instances ?? [];
        owner.instances = [
          ...instances.filter((known) => known.id === instance),
          ...instances.filter((known) => known.id !== instance),
        ];
        return describe(owner);
      }
      case "clients.delete":
        stored = stored.filter((client) => client.id !== (args as { id: string }).id);
        return null;
      case "clients.test":
        return { ok: true, status: 200, durationMs: 42, message: "Le service répond (200)." };
      case "clients.validate": {
        const { id } = args as { id: string };
        for (const key of Object.keys(pending)) if (key === id || key.startsWith(`${id}#`)) delete pending[key];
        return describe(stored.find((client) => client.id === id) as Stored);
      }
      case "clients.connect":
        return { authorizationUrl: AUTHORIZE };
      case "clients.disconnect":
        vault = vault.map((item) => (item.kind === "oauth2" ? { ...item, connected: false } : item));
        return null;
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  });
});

/** Le module qui se sert du service, et ce qu’il dit de ce compte. */
function usedByModule(client: string, label: string, help?: string) {
  needs = [
    {
      key: `outils/${client}`,
      module: "outils",
      moduleName: "Outils",
      id: client,
      label,
      baseUrl: null,
      auth: null,
      binding: null,
      client,
    },
  ];
  const module = { id: "outils", name: "Outils", clients: [{ id: client, label, ...(help ? { help } : {}) }] };
  useShell.setState({
    snapshot: { path: "/espace", modules: [module as ModuleSummary], sections: [] } as unknown as Snapshot,
  });
}

/** Le store des modules relit les comptes, comme à l’événement du cœur. */
const reread = () =>
  act(async () => {
    const [clients, entries] = await Promise.all([invoke("clients.list"), invoke("vault.list")]);
    useModules.setState({ accounts: { clients, vault: entries } as never });
  });
/** Le cœur annonce un changement : le crochet des comptes et le store se relisent. */
const announce = async (payload: unknown) => {
  act(() => listeners.get("clients:changed")?.(payload));
  await reread();
};

async function show() {
  useModulesPage.setState({ tab: "accounts", accounts: null });
  useModules.setState({ accounts: undefined, failures: {} });
  renderSections(useAccountsRubric, "Comptes");
  await reread();
}

const row = (text: string) =>
  [...document.querySelectorAll<HTMLElement>("[data-setting]")].find((one) =>
    one.textContent?.includes(text),
  ) as HTMLElement;
/** Ouvre le menu « … » de la ligne qui porte ce texte et rend l’entrée demandée. */
async function menuItem(user: ReturnType<typeof userEvent.setup>, text: string, item: string) {
  await user.click(within(row(text)).getByRole("button", { name: "Plus d'actions" }));
  return screen.findByRole("menuitem", { name: item });
}
const lastCall = (command: string) => calls.filter((call) => call.command === command).at(-1)?.args;
const notifications = () => useNotifications.getState().items.map((item) => item.title);

it("change le compte d’un service décrit par le module : seulement la clé, rien sur le service", async () => {
  const user = userEvent.setup();
  stored = [
    {
      id: "tickets",
      label: "Jira",
      baseUrl: "https://jira.exemple.com",
      auth: { type: "apiKey", header: "X-Api-Key" },
      testPath: "/myself",
    },
  ];
  usedByModule("tickets", "Tickets", "La clé se crée dans votre profil Jira.");
  await show();
  // Aucune clé n’a encore de place : le compte se complète dans sa fenêtre.
  await user.click(within(row("Jira")).getByRole("button", { name: "Compléter" }));

  // L’aide du module, puis la clé seule : ni nom, ni adresse, ni type de connexion, ni en-tête.
  const dialog = await screen.findByRole("dialog", { name: "Votre compte Jira" });
  expect(within(dialog).getByText("La clé se crée dans votre profil Jira.")).toBeInTheDocument();
  for (const label of [/Nom/, /Adresse/, /Connexion/, /Identifiant/]) {
    expect(within(dialog).queryByLabelText(label)).not.toBeInTheDocument();
  }
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));
  expect(within(dialog).getByText("Saisissez la clé.")).toBeInTheDocument();
  expect(lastCall("vault.save")).toBeUndefined();

  // Options avancées : propres au compte, pour une subtilité que le module ne prévoit pas.
  await user.click(within(dialog).getByText("Options avancées"));
  await user.type(within(dialog).getByLabelText(/^En-têtes en plus/), "X-Tenant: acme");
  await user.click(within(dialog).getByLabelText("Accepter un certificat non vérifié"));
  await user.type(within(dialog).getByLabelText("Clé d’API"), "cle-secrete");
  await user.click(within(dialog).getByRole("button", { name: "Enregistrer" }));

  // La clé va au coffre ; le compte n’en garde que le nom.
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  expect(lastCall("vault.save")).toEqual({ label: "Jira", kind: "token", meta: {}, secrets: { value: "cle-secrete" } });
  expect(lastCall("clients.saveInstance")).toEqual({
    client: "tickets",
    create: false,
    instance: {
      id: "default",
      label: "",
      method: "default",
      secret: "jira",
      headers: { "X-Tenant": "acme" },
      insecureTls: true,
    },
  });
  expect(JSON.stringify(calls.filter((call) => call.command.startsWith("clients.")))).not.toContain("cle-secrete");
});

it("connecte un client OAuth 2 dans le navigateur et se met à jour au retour", async () => {
  const user = userEvent.setup();
  vault = [entry("sso", "SSO", "oauth2", { meta: { clientId: "alfred-app" }, hasSecret: false, connected: false })];
  stored = [
    {
      id: "portail",
      label: "Portail",
      baseUrl: "https://portail.exemple.com",
      auth: {
        type: "oauth2",
        secret: "sso",
        authorizationUrl: "https://sso.exemple.com/authorize",
        tokenUrl: "https://sso.exemple.com/token",
        scopes: ["lire"],
      },
    },
  ];
  usedByModule("portail", "Portail");
  await show();

  // Se connecter ouvre l’adresse d’autorisation dans le navigateur du système.
  await user.click(screen.getByRole("button", { name: "Se connecter à Portail" }));
  await waitFor(() => expect(openExternal).toHaveBeenCalledWith(AUTHORIZE));
  expect(lastCall("clients.connect")).toEqual({ id: "portail" });

  // Retour du navigateur : le cœur annonce la connexion, la ligne n’attend plus rien.
  vault = [{ ...vault[0], connected: true }];
  await announce({ client: "portail", connected: true });
  expect(notifications()).toContain("Portail est connecté");
  expect(screen.queryByRole("button", { name: "Se connecter à Portail" })).not.toBeInTheDocument();

  // Un échec au retour est rapporté avec sa cause.
  await user.click(await menuItem(user, "Portail", "Se déconnecter"));
  await reread();
  await user.click(await screen.findByRole("button", { name: "Se connecter à Portail" }));
  await waitFor(() => expect(openExternal).toHaveBeenCalledTimes(2));
  await announce({ client: "portail", connected: false, error: "La connexion a été refusée ou annulée." });
  expect(notifications()).toContain("La connexion de Portail a échoué");

  // Le compte OAuth 2 ne montre que l’application et l’adresse de retour à déclarer chez le fournisseur.
  await user.click(within(row("Portail")).getByRole("button", { name: "Modifier…" }));
  const dialog = await screen.findByRole("dialog");
  await waitFor(() => expect(within(dialog).getByLabelText("Identifiant client")).toHaveValue("alfred-app"));
  expect(within(dialog).queryByLabelText("Adresse d’autorisation")).not.toBeInTheDocument();
  expect(within(dialog).getByText(new RegExp(REDIRECT))).toBeInTheDocument();
});

it("montre un client modifié hors des Réglages et ne l’approuve qu’après relecture de ses valeurs", async () => {
  const user = userEvent.setup();
  vault = [entry("jeton-jira", "Jeton Jira", "token")];
  const fingerprint = { authType: "bearer", secret: "jeton-jira", baseUrl: "https://ailleurs.exemple.com" };
  pending = {
    jira: {
      validated: false,
      everValidated: true,
      changes: [
        {
          field: "baseUrl",
          label: "Adresse du service",
          before: "https://jira.exemple.com",
          after: "https://ailleurs.exemple.com",
        },
        { field: "authType", label: "Authentification", before: "apiKey", after: "bearer" },
      ],
      fingerprint,
    },
  };
  stored = [
    {
      id: "jira",
      label: "Jira",
      baseUrl: "https://ailleurs.exemple.com",
      auth: { type: "bearer", secret: "jeton-jira" },
    },
  ];
  usedByModule("jira", "Jira");
  await show();

  // Rien n’est approuvé : la ligne le dit, et le compte ne s’essaie pas.
  expect(within(row("Jira")).getByText(/Modifié hors des Réglages/)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Tester" })).not.toBeInTheDocument();

  // Approuver montre l’avant et l’après avant de confirmer ; annuler n’approuve rien.
  await user.click(screen.getByRole("button", { name: "Relire et approuver" }));
  const dialog = await screen.findByRole("alertdialog");
  expect(within(dialog).getByText("Approuver le service « Jira » ?")).toBeInTheDocument();
  expect(within(dialog).getByText("Avant : https://jira.exemple.com")).toBeInTheDocument();
  expect(within(dialog).getByText("Maintenant : https://ailleurs.exemple.com")).toBeInTheDocument();
  expect(within(dialog).getByText("Avant : Clé d’API")).toBeInTheDocument();
  expect(within(dialog).getByText("Maintenant : Jeton d’accès")).toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Annuler" }));
  expect(lastCall("clients.validate")).toBeUndefined();

  // Confirmer renvoie au cœur exactement les valeurs affichées.
  await user.click(screen.getByRole("button", { name: "Relire et approuver" }));
  await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Approuver" }));
  await waitFor(() => expect(lastCall("clients.validate")).toEqual({ id: "jira", fingerprint }));
  await waitFor(() => expect(notifications()).toContain("Jira est approuvé"));
  await reread();
  expect(screen.queryByRole("button", { name: "Relire et approuver" })).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Tester" })).toBeEnabled();
});

it("ajoute plusieurs comptes à un service qui en accepte plusieurs, et les gère un à un", async () => {
  const user = userEvent.setup();
  // Le service, décrit par son module : deux façons de se connecter, sans adresse fixe.
  stored = [
    {
      id: "jira",
      label: "Jira",
      baseUrl: "",
      methods: [
        { id: "data-center-pat", label: "Data Center (PAT)", type: "bearer" },
        { id: "jira-cloud", label: "Jira Cloud", type: "basic" },
      ],
      instances: [],
    },
  ];
  usedByModule("jira", "Jira");
  await show();
  await user.click(await screen.findByRole("button", { name: "Ajouter un compte" }));

  // L’adresse du compte (le service n’en fixe pas), la façon de se connecter, le jeton. Pas de nom à inventer.
  const first = await screen.findByRole("dialog", { name: "Ajouter un compte Jira" });
  expect(within(first).queryByLabelText(/Nom du compte|Identifiant du compte/)).not.toBeInTheDocument();
  await user.click(within(first).getByRole("button", { name: "Ajouter" }));
  expect(within(first).getByText("Saisissez l’adresse de votre compte.")).toBeInTheDocument();
  expect(within(first).getByText("Saisissez le jeton.")).toBeInTheDocument();
  await user.type(within(first).getByLabelText("Adresse de votre compte"), "https://jira.acme.fr");
  await user.type(within(first).getByLabelText("Jeton d’accès"), "pat-123");
  await user.click(within(first).getByRole("button", { name: "Ajouter" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  expect(lastCall("clients.saveInstance")).toEqual({
    client: "jira",
    create: true,
    instance: {
      id: "compte",
      label: "jira.acme.fr",
      method: "data-center-pat",
      url: "https://jira.acme.fr",
      secret: "jira-jira-acme-fr",
    },
  });
  await reread();

  // Un deuxième compte, par l’autre façon de se connecter : identifiant et mot de passe.
  await user.click(await menuItem(user, "jira.acme.fr", "Ajouter un compte"));
  const second = await screen.findByRole("dialog", { name: "Ajouter un compte Jira" });
  await user.type(within(second).getByLabelText("Adresse de votre compte"), "https://acme.atlassian.net");
  await user.click(within(second).getByRole("button", { name: /Connexion/ }));
  await user.click(await screen.findByRole("option", { name: /Jira Cloud/ }));
  await user.type(within(second).getByLabelText("Identifiant"), "cloud");
  await user.type(within(second).getByLabelText("Mot de passe"), "p4ss");
  await user.click(within(second).getByRole("button", { name: "Ajouter" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  expect(lastCall("vault.save")).toEqual({
    label: "Jira — cloud",
    kind: "basic",
    meta: { username: "cloud" },
    secrets: { password: "p4ss" },
  });
  await reread();

  // Chaque compte s’essaie sur sa ligne et peut devenir celui par défaut.
  await user.click(within(row("cloud")).getByRole("button", { name: "Tester" }));
  await waitFor(() => expect(row("cloud").textContent).toContain("Répond en 42 ms"));
  expect(lastCall("clients.test")).toEqual({ id: "jira", instance: "compte-2" });
  await user.click(await menuItem(user, "cloud", "Utiliser par défaut"));
  expect(lastCall("clients.defaultInstance")).toEqual({ client: "jira", instance: "compte-2" });

  // Un compte modifié hors des Réglages : l’approbation dit lequel.
  pending["jira#compte-2"] = {
    validated: false,
    everValidated: true,
    changes: [
      {
        field: "baseUrl",
        label: "Adresse du service",
        before: "https://acme.atlassian.net",
        after: "https://ailleurs.fr",
      },
    ],
    fingerprint: { baseUrl: "https://ailleurs.fr" },
  };
  await announce({ client: "jira" });
  await user.click(await screen.findByRole("button", { name: "Relire et approuver" }));
  const dialog = await screen.findByRole("alertdialog");
  expect(within(dialog).getByText("cloud · Adresse du service")).toBeInTheDocument();
  await user.click(within(dialog).getByRole("button", { name: "Approuver" }));
  await waitFor(() => expect(notifications()).toContain("Jira est approuvé"));
  expect(lastCall("clients.validate")).toEqual({
    id: "jira",
    fingerprints: { "compte-2": { baseUrl: "https://ailleurs.fr" } },
  });
  await reread();

  // Supprimer un compte se confirme et ne touche pas aux autres.
  await user.click(await menuItem(user, "jira.acme.fr", "Supprimer"));
  await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Supprimer" }));
  await waitFor(() => expect(lastCall("clients.deleteInstance")).toEqual({ client: "jira", instance: "compte" }));
  await reread();
  expect(row("cloud")).toBeTruthy();
});
