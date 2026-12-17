/**
 * Une conversation d’agent complète dans l’application entière : le vrai harnais Claude Code de l’interface parle à
 * un faux agent (derrière les commandes `agents.*`) et les outils d’Alfred posent leurs questions par le faux backend.
 */
import "./support/dom";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "../src/App";
import { render } from "../src/features/agent/socle.test-helper";
import { useNotifications } from "../src/shell/notifications";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { getNavigation } from "./support/shell";

it("message, activités, accord, carte de placement, fin de tour enregistrée, puis annulation", async () => {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  const user = userEvent.setup();
  render(<App />);

  // L’espace du lancement précédent est rouvert ; une conversation vide attend le premier message.
  const composer = await screen.findByRole("textbox", { name: /^Message à / });
  expect(screen.getByText("Que puis-je faire pour vous ?")).toBeVisible();
  await user.type(composer, "Ajoute une page pour les recettes de la famille");
  await user.click(screen.getByRole("button", { name: "Envoyer" }));

  // Le harnais est lancé dans l’espace, relié aux outils d’Alfred par la conversation.
  await waitFor(() => expect(backend.agent.spawned).toHaveLength(1));
  const spawned = backend.agent.spawned[0] as {
    provider: string;
    cwd: string;
    conversation: string;
    autonomy: string;
    instructions: string;
  };
  expect(spawned.provider).toBe("claude");
  expect(spawned.cwd).toBe("/Users/lea/Maison");
  // « Demander hors de ses dossiers » : Rust le traduit en `acceptEdits` pour Claude Code.
  expect(spawned.autonomy).toBe("ask");
  expect(String(spawned.instructions)).toContain("/Users/lea/Maison/AGENTS.md");
  const sent = backend.agent.written.find((message) => message.type === "user") as {
    message: { content: Array<{ text: string }> };
  };
  expect(sent.message.content[0]?.text).toBe("Ajoute une page pour les recettes de la famille");

  // Le message et les activités défilent ; une commande attend l’accord de l’utilisateur.
  expect(await screen.findByText("Je regarde ce que contient l’espace.")).toBeVisible();
  // ChoicePrompt : la carte est nommée par l’action à autoriser, sous l’en-tête « Autorisation demandée ».
  const approval = (await screen.findByText("Autorisation demandée")).closest<HTMLElement>("section") as HTMLElement;
  expect(within(approval).getByText("ls modules")).toBeVisible();
  // Le libellé gagne « · 1 appel d’outils » dès que l’activité de space_overview est prise en compte : selon la vitesse de la machine (lent sous Windows), avant ou après cette ligne.
  expect(screen.getByText(/^Autorisation requise/)).toBeVisible();
  await user.click(within(approval).getByRole("option", { name: /Autoriser/ }));
  await waitFor(() => expect(backend.agent.approvalAnswer).toBe("allow"));
  const response = backend.agent.written.find((message) => message.type === "control_response") as {
    response: { request_id: string; response: { behavior: string } };
  };
  expect(response.response).toMatchObject({ request_id: "controle-1", response: { behavior: "allow" } });
  await waitFor(() => expect(screen.queryByText("Autorisation demandée")).not.toBeInTheDocument());

  // `place_page` sans emplacement : la carte demande où mettre la page. L’utilisateur choisit le menu.
  const card = await screen.findByRole("form", { name: "Emplacement de la nouvelle page" });
  expect(within(card).getByRole("textbox", { name: "Titre de la page" })).toHaveValue("Recettes");
  await user.click(within(card).getByRole("radio", { name: "Nouvelle entrée du menu de gauche" }));
  const label = within(card).getByRole("textbox", { name: "Nom dans le menu" });
  await user.clear(label);
  await user.type(label, "Cuisine");
  await user.click(within(card).getByRole("button", { name: "Placer la page" }));
  await waitFor(() =>
    expect(screen.queryByRole("form", { name: "Emplacement de la nouvelle page" })).not.toBeInTheDocument(),
  );
  const placement = backend.calls.find(
    (call) => call.command === "ui.resolve" && (call.args.result as { target?: unknown } | undefined)?.target,
  );
  expect(placement?.args.result).toMatchObject({ title: "Recettes", target: { kind: "menu", label: "Cuisine" } });

  // Fin de tour : la réponse finale, la nouvelle entrée du menu, et les deux photos de l’espace, sans commit.
  expect(await screen.findByText("cuisine/recettes")).toBeVisible();
  const navigation = getNavigation();
  expect(await within(navigation).findByRole("row", { name: "Cuisine" })).toBeVisible();
  const summary = await screen.findByRole("region", { name: "Bilan des modifications" });
  expect(within(summary).getByText("2 fichiers de l’espace de travail modifiés")).toBeVisible();
  expect(backend.lastCall("space.turnChanges")).toEqual({ before: "t1", after: "t2" });
  expect(backend.photos.get("t2")?.files).toEqual([
    "modules/cuisine/module.json",
    "modules/cuisine/pages/recettes.tsx",
  ]);
  await waitFor(() => {
    const saved = [...backend.conversations.values()][0] as {
      turns: Array<{ snapshot?: { before: string; after?: string } }>;
    };
    expect(saved.turns[0]?.snapshot).toEqual({ before: "t1", after: "t2" });
  });

  // Annuler ce tour : confirmation, l’espace reprend sa photo du début, l’entrée disparaît du menu.
  await user.click(within(summary).getByRole("button", { name: "Annuler cette modification" }));
  const confirm = await screen.findByRole("alertdialog");
  await user.click(within(confirm).getByRole("button", { name: "Annuler la modification" }));
  await waitFor(() => expect(backend.lastCall("space.undoTurn")).toEqual({ before: "t1", after: "t2" }));
  await waitFor(() => expect(within(navigation).queryByRole("row", { name: "Cuisine" })).not.toBeInTheDocument());
  expect(screen.queryByRole("region", { name: "Bilan des modifications" })).not.toBeInTheDocument();
  await waitFor(() =>
    expect(useNotifications.getState().items.some((item) => item.title === "Modification annulée")).toBe(true),
  );
  expect(backend.calls.some((call) => call.command === "space.commit" || call.command === "space.undo")).toBe(false);
  expect(backend.unknown, "commandes absentes du faux backend").toEqual([]);
});
