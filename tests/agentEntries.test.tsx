/**
 * Une entrée par agent dans le menu de gauche (AP-6) : Alfred, Builder pour le profil créateur, puis les fiches
 * validées. Chaque entrée est là sans conversation, avec un avatar, son nom et son état (questions `ask_user` en
 * attente). Les entrées s’affichent même quand la liste des agents et la vue de la pastille ne répondent jamais.
 */
import "./support/dom";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness";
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

/** L’arbre des agents : les entrées d’agents voisines partagent un arbre, nommé par leurs titres. */
const agentsTree = () => screen.findByRole("treegrid", { name: /^Alfred, / });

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
it("le nombre de questions qui attendent s’affiche sur l’entrée de l’agent, et suit la pastille", async () => {
  const backend = setup("Questions");
  backend.roster = [veille];
  backend.conversations.set("c-veille", {
    id: "c-veille",
    title: "Relances de décembre",
    provider: "claude",
    cwd: "/Users/lea/Questions",
    autonomy: "workspace",
    unread: false,
    createdAt: 1,
    updatedAt: 1,
    archived: false,
    started: true,
    agent: "veille",
    turns: [],
  });
  backend.pillWaiting = ["c-veille"];
  render(<App />);

  const tree = await agentsTree();
  const entry = await within(tree).findByRole("row", { name: /^Veille/ });
  expect(await within(entry).findByRole("img", { name: "1 question vous attend" })).toHaveTextContent("1");
  expect(within(tree).getByRole("row", { name: "Relances de décembre" })).toBeInTheDocument();
  // Alfred n’a pas de question : pas de compteur.
  expect(within(within(tree).getByRole("row", { name: /^Alfred/ })).queryByRole("img")).toBeNull();

  backend.pillWaiting = [];
  act(() => backend.emit("pill:state", null));
  await waitFor(() => expect(within(entry).queryByRole("img", { name: /question/ })).toBeNull());
});

it("chaque agent a son entrée, sans conversation : avatar, nom, « + » au survol", async () => {
  const backend = setup("Entrees");
  backend.roster = [veille];
  const user = userEvent.setup();
  render(<App />);

  const tree = await agentsTree();
  await waitFor(() => expect(tree).toHaveAccessibleName("Alfred, Builder, Veille"));
  for (const name of ["Alfred", "Builder", "Veille"]) {
    const row = within(tree).getByRole("row", { name });
    // L’avatar est masqué aux lecteurs d’écran : le nom est écrit à côté.
    expect(row.querySelector(".socle-avatar")).not.toBeNull();
    expect(within(row).queryByRole("img", { name })).toBeNull();
  }
  // Pas de conversation : aucune ligne sous les entrées, et le « + » vient au survol.
  const entry = within(tree).getByRole("row", { name: "Veille" });
  expect(within(entry).queryByRole("button", { name: "Nouvelle conversation avec Veille" })).toBeNull();
  await user.hover(entry);
  await user.click(await within(entry).findByRole("button", { name: "Nouvelle conversation avec Veille" }));
  // La conversation démarre avec cet agent : la page de l’agent s’ouvre.
  await waitFor(() => expect(useShell.getState().view).toEqual({ kind: "agent" }));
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
