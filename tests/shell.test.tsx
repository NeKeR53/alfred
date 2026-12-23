/**
 * Parcours de la coquille, application entière contre le faux backend : accueil et ouverture d’un espace, navigation
 * entre la page Agent, une section à plusieurs onglets, son panneau et les rubriques des Réglages, palette de
 * commandes, demande d’accord d’accès.
 */
import "./support/dom";
import { act, configure, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, expect, it } from "vitest";
import { App } from "../src/App";
import { pressRowAction } from "../src/features/space/sections.test-helper";
import { handleFrameRequest } from "../src/shell/frameBridge";
import { FakeBackend, frameKeyOf } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { compileRubrics } from "./support/settings";
import { findShellNavigation } from "./support/shell";

beforeAll(compileRubrics, 60_000);

// Poste ou CI chargés : l’accueil et les pages se chargent à la demande, le parcours attend plus longtemps.
configure({ asyncUtilTimeout: 10_000 });

it("de l’accueil à un espace de travail construit : navigation, Réglages, palette et accord d’accès", async () => {
  const backend = new FakeBackend().install();
  const user = userEvent.setup();
  render(<App />);

  // Accueil : aucun espace mémorisé, le parcours du premier démarrage. Un espace créé dans le dossier choisi.
  expect(await screen.findByRole("heading", { name: "Bonjour, je suis Alfred" })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Commencer" }));
  await user.type(screen.getByRole("textbox", { name: "Nom de l’espace" }), "Maison");
  const folder = screen.getByRole("textbox", { name: "Dossier" });
  expect(folder).toHaveValue("/Users/lea/Alfred/Maison");
  await user.clear(folder);
  await user.type(folder, "/Users/lea/Maison");
  await user.click(screen.getByRole("button", { name: "Créer l’espace" }));
  await user.click(await screen.findByRole("button", { name: "Plus tard" }));
  // Mémoire : rien à noter pour l’instant.
  expect(await screen.findByRole("heading", { name: "Votre mémoire" })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Plus tard" }));
  await user.click(await screen.findByRole("button", { name: "Plus tard" }));
  await user.click(await screen.findByRole("button", { name: "Ouvrir Alfred" }));

  // Espace ouvert, encore vide : la page Agent invite à construire.
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();
  expect(backend.lastCall("space.open")).toEqual({ path: "/Users/lea/Maison", name: "Maison" });
  // Aucune section : pas d’arbre de sections (socle-ui 2.13, D-623), seul le menu de gauche.
  const navigation = await findShellNavigation();
  expect(screen.queryByRole("treegrid", { name: "Navigation principale" })).not.toBeInTheDocument();

  // Après les pages, la section Agents, Alfred en tête (AP-15). En bas du menu, dans cet ordre : Création et Activité
  // (profil créateur), l’espace (qui ouvre le menu des espaces), puis le compte et Réglages.
  const agents = screen.getByRole("treegrid", { name: "Agents" });
  expect(within(agents).getByRole("row", { name: "Alfred" })).toBeInTheDocument();
  const footer = screen.getByRole("treegrid", { name: "Navigation du bas" });
  expect(within(footer).queryByRole("row", { name: "Agent" })).not.toBeInTheDocument();
  expect(agents.compareDocumentPosition(footer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  const switcher = screen.getByRole("button", { name: /^Espace de travail : Maison/ });
  expect(screen.getByRole("button", { name: "Réglages" })).toBeInTheDocument();
  expect(footer.compareDocumentPosition(switcher) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  // Pas de champ de recherche dans le menu : ⌘K ouvre la palette.
  expect(within(navigation).queryByRole("searchbox")).not.toBeInTheDocument();
  await user.click(switcher);
  expect(await screen.findByRole("menuitem", { name: "Créer un espace de travail…" })).toBeVisible();
  await user.keyboard("{Escape}");
  await waitFor(() =>
    expect(screen.queryByRole("menuitem", { name: "Créer un espace de travail…" })).not.toBeInTheDocument(),
  );

  // L’agent construit dans le dossier : le backend signale le changement, la navigation se relit.
  backend.withSpace("/Users/lea/Maison", "Maison", builtModules());
  act(() => backend.emit("space:changed"));
  const suivi = await within(navigation).findByRole("row", { name: "Suivi" });
  expect(within(navigation).getByRole("row", { name: "Notes" })).toBeVisible();
  // Les sections suivent directement le nom de l’espace, sans libellé de groupe.
  expect(within(navigation).queryByText("Espace de travail")).not.toBeInTheDocument();
  expect(backend.commandsCalled()).toContain("db.applyMigrations");

  // Section à deux onglets : la page s’affiche dans son cadre, avec son panneau de droite.
  await user.click(suivi);
  expect(screen.getByRole("heading", { level: 1, name: "Suivi" })).toBeVisible();
  const tabs = screen.getByRole("tablist");
  expect(
    within(tabs)
      .getAllByRole("tab")
      .map((tab) => tab.textContent),
  ).toEqual(["Tâches", "Échéances"]);
  expect(await screen.findByTitle("Tâches")).toHaveAttribute("sandbox", "allow-scripts allow-forms");
  // Rien de choisi : ni panneau de droite, ni son bouton. Une sélection publiée par la page le fait apparaître.
  expect(screen.queryByTitle("Détail")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /panneau de droite/i })).not.toBeInTheDocument();
  const taches = { kind: "page", module: "suivi", reference: "suivi/taches" } as const;
  await act(() => handleFrameRequest(taches, "shell.publish", { selection: { tache: 1 } }));
  expect(await screen.findByTitle("Détail")).toBeInTheDocument();
  const page = screen.getByTitle("Tâches") as HTMLIFrameElement;
  expect(page.src).toContain("module=suivi");
  expect(page.src).toContain(`key=${frameKeyOf("suivi")}`);
  expect(page.src).toContain("page=taches");

  // Le panneau de droite se masque et se réaffiche par le bouton de la barre du haut.
  const detailToggle = screen.getByRole("button", { name: /panneau de droite/i, pressed: true });
  await user.click(detailToggle);
  await waitFor(() => expect(screen.queryByTitle("Détail")).not.toBeInTheDocument());
  await user.click(screen.getByRole("button", { name: /panneau de droite/i, pressed: false }));
  expect(await screen.findByTitle("Détail")).toBeInTheDocument();

  // L’autre onglet n’est pas encore écrit : l’utilisateur le voit en cours de création.
  await user.click(within(tabs).getByRole("tab", { name: "Échéances" }));
  expect(await screen.findByText("Page en cours de création")).toBeVisible();
  expect(screen.queryByTitle("Détail")).not.toBeInTheDocument();

  // La page Création, au pied de la barre latérale : ce que le créateur crée, le tableau de bord de ses modules, sans
  // onglet. Les modules installés, les skills, les comptes et les marketplaces sont dans les Réglages.
  await user.click(within(footer).getByRole("row", { name: "Création" }));
  // La page est chargée à la première visite : plus de temps que le délai par défaut sur une machine chargée.
  expect(await screen.findByRole("grid", { name: "Modules développés ici" }, { timeout: 5000 })).toBeVisible();
  for (const tab of ["Tableau de bord", "Installés", "Skills", "Comptes et clés", "Marketplaces"])
    expect(screen.queryByRole("tab", { name: tab })).toBeNull();

  // Retour à la page Agent, puis les Réglages : une fenêtre par-dessus l’app, rubriques dans sa barre latérale.
  // La section se remonte avec les pages construites : elle se relit.
  await user.click(within(screen.getByRole("treegrid", { name: "Agents" })).getByRole("row", { name: "Alfred" }));
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Réglages" }));
  const settings = await screen.findByRole("dialog", { name: "Réglages" });
  // La rubrique ouverte remonte le gabarit : la navigation se relit à chaque fois.
  const nav = () => within(settings).getByRole("navigation", { name: /Rubriques des réglages/i });
  const categories = () =>
    // L’avancée de « Premiers pas » suit son nom (« 3/4 ») : l’ordre se lit sans elle.
    [...nav().querySelectorAll<HTMLElement>("button[data-category]")].map((item) =>
      item.textContent?.replace(/\d+\/\d.*$/, ""),
    );
  // Quinze lignes, plus « Premiers pas » et l’Atelier du créateur ; un module n’a pas de ligne.
  expect(categories()).toEqual([
    "Premiers pas",
    "Apparence",
    "Menu",
    "Voix",
    "Raccourcis",
    "Agents",
    "Modèles",
    "Mémoire",
    "Automatisations",
    "Modules",
    "Skills",
    "Comptes",
    "Accès",
    "Sauvegardes",
    "Espaces",
    "Système",
    "Atelier",
  ]);
  // « Premiers pas » seul en tête ; puis les groupes titrés : celui de l’espace porte son nom.
  expect(
    within(nav())
      .getAllByText(/^(Vous|Alfred|Maison|Ordinateur)$/)
      .filter((title) => !title.closest("button"))
      .map((title) => title.textContent),
  ).toEqual(["Vous", "Alfred", "Maison", "Ordinateur"]);
  // Les Réglages s’ouvrent sur « Premiers pas » ; Espaces montre la liste des espaces.
  expect(await within(settings).findByRole("heading", { level: 1, name: "Premiers pas" })).toBeVisible();
  await user.click(within(nav()).getByRole("button", { name: "Espaces" }));
  expect(await within(settings).findByRole("list", { name: "Vos espaces" })).toBeVisible();
  const expected: Record<string, string> = {
    Agents: "Un nouvel agent est",
    Atelier: "Derniers changements",
    Menu: "Masquées",
    Accès: "Aucun module ne touche",
  };
  for (const [item, text] of Object.entries(expected)) {
    await user.click(within(nav()).getByRole("button", { name: item }));
    expect((await within(settings).findAllByText(new RegExp(text)))[0], `rubrique ${item}`).toBeVisible();
  }
  // Une page placée dans les Réglages s’ouvre depuis la page de son module, et y ramène.
  await user.click(within(nav()).getByRole("button", { name: "Modules" }));
  await user.type(within(nav()).getByRole("searchbox"), "suivi");
  await user.click(await within(nav()).findByRole("button", { name: "Suivi" }));
  expect(await within(settings).findByRole("heading", { level: 1, name: "Suivi" })).toBeVisible();
  await user.clear(within(nav()).getByRole("searchbox"));
  // Le titre de la fiche s’affiche avant son contenu, qui se charge à la première ouverture.
  await within(settings).findAllByText("Préférences du suivi");
  await pressRowAction(user, "Préférences du suivi", "Ouvrir");
  expect(await within(settings).findByTitle("Préférences du suivi")).toBeInTheDocument();
  await user.click(within(settings).getByRole("button", { name: "Suivi" }));
  expect(await within(settings).findByRole("heading", { level: 1, name: "Suivi" })).toBeVisible();

  // La recherche trouve les rubriques et leurs réglages ; Échap rend ensuite la page Agent.
  await user.type(within(nav()).getByRole("searchbox"), "voix");
  await waitFor(() => expect(categories()[0]).toBe("Voix"));
  // Le premier Échap vide la recherche (socle-ui, D-826) ; le second quitte.
  await user.keyboard("{Escape}");
  await waitFor(() => expect(categories()[0]).toBe("Premiers pas"));
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "Réglages" })).not.toBeInTheDocument());
  expect(screen.getByText("Que puis-je faire pour vous ?")).toBeVisible();

  // Ce qui tourne seul et le Journal ont leur page : l’entrée Activité du pied de la barre latérale.
  await user.click(screen.getByRole("row", { name: /^Activité/ }));
  expect(await screen.findByRole("tab", { name: "Suivi" })).toBeVisible();
  expect(await screen.findByText("Rien ne tourne seul")).toBeVisible();
  await user.click(screen.getByRole("tab", { name: "Historique" }));
  expect(await screen.findByText("Aucune exécution")).toBeVisible();
  await user.click(screen.getByRole("row", { name: "Alfred" }));
  expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();

  // Palette de commandes (Cmd+K sur macOS) : elle trouve une page et y mène.
  await user.keyboard("{Meta>}k{/Meta}");
  const palette = await screen.findByRole("dialog", { name: "Palette de commandes" });
  await user.type(within(palette).getByPlaceholderText("Rechercher une page, une fonction ou une commande…"), "Carnet");
  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.getByRole("heading", { name: "Notes" })).toBeVisible());
  expect(await screen.findByTitle("Carnet")).toBeInTheDocument();

  // Une page demande un client : la question est posée à l’utilisateur, qui accorde ; l’accord est mémorisé.
  let answer: Promise<{ result?: unknown; error?: string }> | undefined;
  act(() => {
    answer = backend.ask("permission:ask", {
      subject: { kind: "page", module: "notes", reference: "notes/carnet" },
      resource: "client:jira",
      label: "le client Jira",
    });
  });
  const dialog = await screen.findByRole("dialog", { name: "Autoriser l’accès au client Jira ?" });
  expect(within(dialog).getByText("Autoriser l’accès au client Jira ?")).toBeVisible();
  expect(within(dialog).getByText(/La page « Carnet » \(notes\/carnet\) veut utiliser le client Jira/)).toBeVisible();
  await user.click(within(dialog).getByRole("button", { name: "Autoriser" }));
  expect(await answer).toEqual({ result: { granted: true } });
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Autoriser l’accès au client Jira ?" })).not.toBeInTheDocument(),
  );

  expect(backend.unknown, "commandes absentes du faux backend").toEqual([]);
}, 20_000);
