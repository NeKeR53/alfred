/**
 * Section Agents du menu de gauche (AP-15) : les pages d’abord, puis la section « Agents ». Alfred y est toujours en
 * haut, puis Builder (profil créateur), puis les fiches validées : tous au même niveau, chacun avec son icône, comme
 * une page. Ni sous-pages, ni dépliage.
 * Aucune conversation dans le menu : un clic sur un agent ouvre son fil unique. À droite : le nombre de questions
 * (`ask_user`) qui attendent. Les entrées s’affichent même quand la liste des agents et la pastille ne répondent jamais.
 */
import "./support/dom";
import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness";
import type { ConversationHeader } from "../src/features/agent/model";
import { useAgents } from "../src/features/agent/store";
import { resetModules } from "../src/features/modules/store";
import { usePalette } from "../src/features/palette/store";
import { agentEntries, agentEntryLabel, useAgentZone } from "../src/shell/agentZone";
import { forgetDomainStores } from "../src/shell/domainStore";
import { useShortcuts } from "../src/shell/shortcuts";
import { useShell } from "../src/shell/store";
import type { AgentEntry } from "../src/shell/types";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";

const veille = {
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

function conversation(id: string, title: string, at: number, patch: Record<string, unknown> = {}) {
  return {
    id,
    title,
    provider: "claude",
    cwd: "/espace",
    autonomy: "workspace",
    unread: false,
    createdAt: at,
    updatedAt: at,
    archived: false,
    started: true,
    turns: [
      {
        id: `${id}-t1`,
        user: { text: `Bonjour ${title}`, attachments: [], contexts: [] },
        items: [],
        status: "done",
        startedAt: at,
        endedAt: at,
      },
    ],
    ...patch,
  };
}

/** La section Agents : un arbre à part, nommé par son titre. */
const agentsTree = () => screen.findByRole("treegrid", { name: "Agents" });

/** Un espace par test : la liste des conversations est lue une fois par espace. */
function setup(name: string) {
  const backend = new FakeBackend().install().withSpace(`/Users/lea/${name}`, name, builtModules());
  backend.settings.set("shell.profile", "creator");
  localStorage.setItem("alfred.agents.installed", JSON.stringify(["claude"]));
  return backend;
}

beforeEach(() => {
  // Les stores partagés écoutent le faux cœur de leur premier test : chaque test repart du sien.
  forgetDomainStores();
  resetModules();
  useShell.setState({ ...useShell.getInitialState(), profile: "creator" }, true);
  useHarnesses.setState({ probes: {} });
});

// En premier : la source d’événements de l’app est ouverte une fois par fichier, au faux cœur du premier test.
it("le nombre de questions qui attendent s’affiche sur l’entrée de l’agent, sans ses conversations, et suit la pastille", async () => {
  const backend = setup("Questions");
  backend.roster = [veille];
  backend.conversations.set("c-veille", conversation("c-veille", "Relances de décembre", 1, { agent: "veille" }));
  backend.pillWaiting = ["c-veille"];
  render(<App />);

  const tree = await agentsTree();
  const entry = await within(tree).findByRole("row", { name: "Veille" });
  await waitFor(() => expect(entry).toHaveTextContent(/^Veille1$/));
  // Plus aucune conversation dans le menu : ni ici, ni ailleurs dans la navigation.
  expect(within(screen.getByRole("navigation")).queryByText("Relances de décembre")).toBeNull();
  // Alfred n’a pas de question : pas de compteur.
  expect(within(tree).getByRole("row", { name: "Alfred" })).toHaveTextContent(/^Alfred$/);

  backend.pillWaiting = [];
  act(() => backend.emit("pill:state", null));
  await waitFor(() => expect(entry).toHaveTextContent(/^Veille$/));
});

it("les pages, puis la section Agents : Alfred en haut, puis les autres agents au même niveau, avec une icône", async () => {
  const backend = setup("Ordre");
  backend.roster = [veille];
  backend.conversations.set("c1", conversation("c1", "Factures", 1));
  render(<App />);

  const tree = await agentsTree();
  await within(tree).findByRole("row", { name: "Veille" });
  // Les pages viennent avant la section Agents, dans l’ordre du document.
  const pages = screen.getByRole("treegrid", { name: "Navigation principale" });
  expect(pages.compareDocumentPosition(tree) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  const rows = within(tree).getAllByRole("row");
  // Un seul niveau sous le titre : aucune entrée ne se déplie, aucune n’en contient une autre.
  expect(
    rows.map((row) => [
      row.getAttribute("aria-label"),
      row.getAttribute("aria-level"),
      row.getAttribute("aria-expanded"),
    ]),
  ).toEqual([
    ["Agents", "1", "true"],
    ["Alfred", "2", null],
    ["Builder", "2", null],
    ["Veille", "2", null],
  ]);
  // Chaque agent a son icône, comme une page : son nom tombe dans la même colonne que celui des pages.
  for (const row of rows.slice(1)) expect(row.querySelector("svg")).not.toBeNull();
  // Ni « Nouvelle conversation », ni « + » par agent, ni tri, ni entrée « Agent » au pied du menu.
  const navigation = screen.getByRole("navigation");
  expect(within(navigation).queryByRole("button", { name: /Nouvelle conversation/ })).toBeNull();
  expect(within(navigation).queryByRole("button", { name: /Trier/ })).toBeNull();
  expect(within(navigation).queryByRole("row", { name: /^Agent$/ })).toBeNull();
  expect(within(navigation).queryByText("Factures")).toBeNull();
});

it("« + » au titre de la section ouvre « Nouvel agent » ; un clic envoie la demande à Alfred, dans son fil (AP-105)", async () => {
  setup("Plus");
  const send = vi.spyOn(useAgents.getState(), "send");
  const user = userEvent.setup();
  render(<App />);

  const tree = await agentsTree();
  await user.click(within(tree).getByRole("button", { name: "Nouvel agent" }));
  expect(await screen.findByText("Que doit-il faire ?", undefined, { timeout: 5000 })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Suivre mes factures" }));
  await waitFor(() => expect(useShell.getState().view).toEqual({ kind: "agent" }));
  await waitFor(() => expect(send).toHaveBeenCalled());
  expect(send.mock.calls[0]?.[1].text).toBe("Crée un agent. Ce qu’il doit faire : Suivre mes factures");
  expect(send.mock.calls[0]?.[0]).toBe(useAgents.getState().activeId);
});

it("« Remplir la fiche » ouvre le formulaire complet, vide (AP-107, AP-105)", async () => {
  setup("Fiche vide");
  const user = userEvent.setup();
  render(<App />);

  const tree = await agentsTree();
  await user.click(within(tree).getByRole("button", { name: "Nouvel agent" }));
  await user.click(await screen.findByRole("button", { name: /Remplir la fiche/ }, { timeout: 5000 }));
  expect(useShell.getState().view).toEqual({ kind: "settings" });
  expect(await screen.findByRole("dialog", { name: "Nouvel agent" }, { timeout: 5000 })).toBeVisible();
});

it("la barre du haut montre le carré de l’agent, son nom, et ouvre sa fiche à droite, puis la ferme (AP-107, AP-108)", async () => {
  const backend = setup("Fiche");
  backend.roster = [veille];
  render(<App />);

  const tree = await agentsTree();
  const user = userEvent.setup();
  const bar = screen.getByRole("banner");
  expect(await within(bar).findByRole("button", { name: "Réglages de Alfred" })).toBeVisible();
  await user.click(await within(tree).findByRole("row", { name: "Veille" }));
  const card = await within(bar).findByRole("button", { name: "Réglages de Veille" });
  await user.click(card);
  expect(await screen.findByRole("button", { name: "Tous ses réglages" }, { timeout: 5000 })).toBeVisible();
  expect(card).toHaveAttribute("aria-pressed", "true");
  await user.click(card);
  await waitFor(() => expect(screen.queryByRole("button", { name: "Tous ses réglages" })).toBeNull());
});

it("la recherche du menu ouvre la palette ; son raccourci retiré n’est plus montré (AP-107)", async () => {
  setup("Recherche");
  render(<App />);

  await agentsTree();
  const search = within(screen.getByRole("banner")).getByRole("button", { name: "Rechercher" });
  expect(search).toHaveTextContent(/K$/);
  act(() => useShortcuts.setState({ custom: { palette: null } }));
  expect(search).toHaveTextContent(/^Rechercher$/);
  await userEvent.setup().click(search);
  expect(usePalette.getState().open).toBe(true);
  act(() => usePalette.setState({ open: false }));
  act(() => useShortcuts.setState({ custom: {} }));
});

it("Alfred reste en haut, même quand la liste des agents le donne après les autres", () => {
  const entries = agentEntries([], () => "idle", [
    { id: "veille", name: "Veille" },
    { id: "builder", name: "Builder", icon: "hammer" },
    { id: "alfred", name: "Alfred" },
  ]);
  expect(entries.map((entry) => [entry.name, entry.icon])).toEqual([
    ["Alfred", undefined],
    ["Veille", undefined],
    ["Builder", "hammer"],
  ]);
});

it("une question posée pendant une automatisation compte pour l’agent qu’elle nomme (AP-53)", () => {
  const entries = agentEntries(
    [],
    () => "idle",
    [
      { id: "alfred", name: "Alfred" },
      { id: "mails", name: "Mails" },
    ],
    [{ conversation: "agent:mails" }],
  );
  expect(entries.map((entry) => [entry.id, entry.questions])).toEqual([
    ["alfred", 0],
    ["mails", 1],
  ]);
});

it("Alfred confie et finit : seul l’agent est au travail ; il rend compte et Alfred parle : Alfred l’est (AP-115)", () => {
  const thread = (id: string, patch: Record<string, unknown> = {}) =>
    conversation(id, id, 1, patch) as never as ConversationHeader;
  const headers = [
    thread("fil-alfred"),
    thread("fil-mails", { agent: "mails" }),
    // Une seconde mission d’Alfred à Mails, et le worker que Mails a lancé.
    thread("mission", { agent: "mails", parent: "fil-alfred" }),
    thread("aide", { parent: "fil-mails" }),
    thread("perdu", { agent: "retiré" }),
    thread("worker", { parent: "fil-alfred" }),
  ];
  const working = (...busy: string[]) =>
    agentEntries(headers, (header) => (busy.includes(header.id) ? "working" : "idle"), [
      { id: "alfred", name: "Alfred" },
      { id: "mails", name: "Mails" },
    ]).flatMap((entry) => (entry.working ? [entry.id] : []));
  expect(working("fil-alfred")).toEqual(["alfred"]);
  expect(working("fil-mails")).toEqual(["mails"]);
  expect(working("mission")).toEqual(["mails"]);
  expect(working("aide")).toEqual(["mails"]);
  expect(working("perdu")).toEqual([]);
  expect(working("fil-alfred", "mission")).toEqual(["alfred", "mails"]);
  // Un worker sans fiche est le travail d’Alfred.
  expect(working("worker")).toEqual(["alfred"]);
});

it("les échecs pas encore vus des automatisations s’ajoutent au compteur de leur responsable (A-32)", () => {
  const [alfred, veilleEntry] = agentEntries(
    [],
    () => "idle",
    [
      { id: "alfred", name: "Alfred" },
      { id: "veille", name: "Veille", alerts: 2 },
    ],
    [{ conversation: "c-inconnue" }],
  );
  expect(alfred).toMatchObject({ questions: 1 });
  expect(alfred?.alerts).toBeUndefined();
  expect(veilleEntry).toMatchObject({ questions: 0, alerts: 2 });
  expect(agentEntryLabel(veilleEntry as AgentEntry)).toBe("Veille, 2 automatisations en échec");
  expect(agentEntryLabel({ ...(veilleEntry as AgentEntry), questions: 1 })).toBe(
    "Veille, 1 question vous attend, 2 automatisations en échec",
  );
});

it("profil utilisateur sans fiche : Alfred seul sous le titre, sélectionné, avec ses questions à droite", async () => {
  const backend = setup("Seul");
  backend.settings.set("shell.profile", "user");
  backend.conversations.set("c-alfred", conversation("c-alfred", "Factures", 1));
  backend.pillWaiting = ["c-alfred"];
  useShell.setState({ profile: "user" });
  render(<App />);

  const tree = await agentsTree();
  await waitFor(() =>
    expect(
      within(tree)
        .getAllByRole("row")
        .map((row) => row.getAttribute("aria-label")),
    ).toEqual(["Agents", "Alfred"]),
  );
  const alfred = within(tree).getByRole("row", { name: "Alfred" });
  expect(alfred).toHaveAttribute("aria-selected", "true");
  await waitFor(() => expect(alfred).toHaveTextContent(/^Alfred1$/));
});

it("un clic sur Alfred ouvre son fil : sa conversation la plus récente est adoptée, sans perte ni archive", async () => {
  const backend = setup("Adoption");
  backend.conversations.set("ancienne", conversation("ancienne", "Ancienne", 1));
  backend.conversations.set("recente", conversation("recente", "Factures", 2));
  const user = userEvent.setup();
  render(<App />);

  const tree = await agentsTree();
  await user.click(within(tree).getByRole("row", { name: "Alfred" }));
  await waitFor(() => expect(useAgents.getState().activeId).toBe("recente"));
  expect(useShell.getState().view).toEqual({ kind: "agent" });
  await waitFor(() => expect(useAgents.getState().loaded.recente?.thread).toBe(true));
  // Les messages restent ; l’autre conversation aussi, ni archivée ni changée : elle va dans l’historique de la page.
  expect(useAgents.getState().loaded.recente?.turns).toHaveLength(1);
  expect(useAgents.getState().loaded.recente?.title).toBe("Factures");
  const old = useAgents.getState().headers.find(({ id }) => id === "ancienne");
  expect(old).toMatchObject({ archived: false });
  expect(old?.thread).toBeUndefined();
});

it("un clic sur un agent sans conversation crée son fil, avec l’agent de la fiche", async () => {
  const backend = setup("Creation");
  backend.roster = [veille];
  const user = userEvent.setup();
  render(<App />);

  const tree = await agentsTree();
  await user.click(await within(tree).findByRole("row", { name: "Veille" }));
  await waitFor(() => expect(useAgents.getState().activeId).not.toBeNull());
  const id = useAgents.getState().activeId ?? "";
  expect(useAgents.getState().loaded[id]).toMatchObject({ agent: "veille", thread: true, title: "Veille" });
  expect(useShell.getState().view).toEqual({ kind: "agent" });
  // Un second clic retrouve le même fil : un seul fil par agent.
  await user.click(within(tree).getByRole("row", { name: "Alfred" }));
  await user.click(within(tree).getByRole("row", { name: "Veille" }));
  await waitFor(() => expect(useAgents.getState().activeId).toBe(id));
  expect(useAgents.getState().headers.filter((header) => header.agent === "veille")).toHaveLength(1);
});

it("les entrées s’affichent quand la liste des agents et la pastille ne répondent jamais", async () => {
  const backend = setup("Muet");
  backend.rosterHang = true;
  backend.pillHang = true;
  render(<App />);

  // Alfred et Builder sont connus sans le cœur ; les fiches attendent la réponse.
  const tree = await agentsTree();
  expect(within(tree).getByRole("row", { name: "Alfred" })).toBeInTheDocument();
  expect(within(tree).getByRole("row", { name: "Builder" })).toBeInTheDocument();
  expect(within(tree).queryByRole("row", { name: "Veille" })).toBeNull();
  expect(screen.getByText("Que puis-je faire pour vous ?")).toBeVisible();
});

it("un morceau de réponse ne redessine pas la bande : les entrées gardent la même valeur", async () => {
  const backend = setup("Flux");
  backend.roster = [veille];
  render(<App />);
  const tree = await agentsTree();
  await within(tree).findByRole("row", { name: "Veille" });
  const { result, rerender } = renderHook(() => useAgentZone());
  await waitFor(() => expect(result.current.agents).toHaveLength(3));
  const before = result.current;
  // `App` se rend à chaque morceau : la zone, elle, ne change pas.
  rerender();
  expect(result.current).toBe(before);
});
