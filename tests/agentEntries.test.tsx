/**
 * Section Agents du menu de gauche (AP-15) : les pages d’abord, puis la section « Agents ». Alfred y est en premier,
 * avec son icône comme une page ; Builder (profil créateur) et les fiches validées sont ses sous-pages, en retrait.
 * Aucune conversation dans le menu : un clic sur un agent ouvre son fil unique. À droite : le nombre de questions
 * (`ask_user`) qui attendent. Les entrées s’affichent même quand la liste des agents et la pastille ne répondent jamais.
 */
import "./support/dom";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness";
import { useAgents } from "../src/features/agent/store";
import { resetModules } from "../src/features/modules/store";
import { forgetDomainStores } from "../src/shell/domainStore";
import { useShell } from "../src/shell/store";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";

const veille = {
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

it("les pages d’abord, puis la section Agents : Alfred en premier avec son icône, les autres agents en retrait", async () => {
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
  expect(rows.map((row) => [row.getAttribute("aria-label"), row.getAttribute("aria-level")])).toEqual([
    ["Agents", "1"],
    ["Alfred", "2"],
    ["Builder", "3"],
    ["Veille", "3"],
  ]);
  // Alfred a son icône, comme une page ; ses sous-agents n’en ont pas : leur nom tombe dans la colonne des libellés.
  expect(rows[1]?.querySelector("svg")).not.toBeNull();
  expect(rows[2]?.querySelector("svg")).toBeNull();
  expect(rows[3]?.querySelector("svg")).toBeNull();
  // Ni « Nouvelle conversation », ni « + » par agent, ni tri, ni entrée « Agent » au pied du menu.
  const navigation = screen.getByRole("navigation");
  expect(within(navigation).queryByRole("button", { name: /Nouvelle conversation/ })).toBeNull();
  expect(within(navigation).queryByRole("button", { name: /Trier/ })).toBeNull();
  expect(within(navigation).queryByRole("row", { name: /^Agent$/ })).toBeNull();
  expect(within(navigation).queryByText("Factures")).toBeNull();
  // Les réglages des agents restent à un clic, au titre de la section (au survol).
  await userEvent.setup().hover(rows[0] as HTMLElement);
  await userEvent.setup().click(await within(tree).findByRole("button", { name: "Réglages des agents", hidden: true }));
  await waitFor(() => expect(useShell.getState().view).toEqual({ kind: "settings" }));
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
