/**
 * La voix dans l’application entière (AP-11) : une demande dictée part comme un message, avec la consigne « Demande
 * vocale » ; à la fin du tour, Alfred dit seulement l’utile (la phrase de `alfred say`, ou un résumé sûr), jamais toute
 * sa réponse ni ce qu’il a écrit en chemin. Une demande tapée n’est pas lue. Une voix qui ne répond jamais ne bloque
 * rien.
 */
import "./support/dom";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "../src/App";
import { renderWithSocle as render } from "../src/features/space/sections.test-helper";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";

async function finishTurn(user: ReturnType<typeof userEvent.setup>) {
  // ChoicePrompt : la carte est nommée par l’action à autoriser, sous l’en-tête « Autorisation demandée ».
  const approval = (await screen.findByText("Autorisation demandée")).closest<HTMLElement>("section") as HTMLElement;
  await user.click(within(approval).getByRole("option", { name: /Autoriser/ }));
  const card = await screen.findByRole("form", { name: "Emplacement de la nouvelle page" });
  await user.click(within(card).getByRole("radio", { name: "Nouvelle entrée du menu de gauche" }));
  await user.click(within(card).getByRole("button", { name: "Placer la page" }));
  // Des messages qui s’enchaînent n’ont qu’un bilan, à la fin de la suite.
  await waitFor(() => expect(screen.getAllByRole("region", { name: "Bilan des modifications" })).toHaveLength(1));
}

const replies = (backend: FakeBackend) => backend.calls.filter((call) => call.command === "voice.reply.speak");
const userMessages = (backend: FakeBackend) => backend.agent.written.filter((message) => message.type === "user");

async function dictate(backend: FakeBackend, user: ReturnType<typeof userEvent.setup>) {
  const before = userMessages(backend).length;
  await user.click(await screen.findByRole("button", { name: "Dicter un message" }));
  const stop = await screen.findByRole("button", { name: "Terminer la dictée et envoyer" });
  expect(screen.getByRole("textbox", { name: /^Message à / })).toHaveAttribute("aria-placeholder", "Je vous écoute…");
  await user.click(stop);
  await waitFor(() => expect(userMessages(backend)).toHaveLength(before + 1));
}

async function type(backend: FakeBackend, user: ReturnType<typeof userEvent.setup>, text: string) {
  const before = userMessages(backend).length;
  await user.type(screen.getByRole("textbox", { name: /^Message à / }), text);
  await user.click(screen.getByRole("button", { name: "Envoyer" }));
  await waitFor(() => expect(userMessages(backend)).toHaveLength(before + 1));
}

it("Alfred ne dit que l’utile d’une réponse à une demande dictée, jamais une demande tapée, sans rien bloquer", async () => {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  backend.voice.configured = true;
  backend.voice.transcript = "Ajoute une page pour les recettes";
  const user = userEvent.setup();
  render(<App />);

  await dictate(backend, user);
  const sent = userMessages(backend)[0] as { message: { content: Array<{ text: string }> } };
  const text = sent.message.content[0]?.text ?? "";
  expect(text.startsWith("Ajoute une page pour les recettes")).toBe(true);
  // L’agent apprend que la demande est vocale : il donnera sa phrase à dire par `alfred say`.
  expect(text).toContain("Demande vocale");
  expect(text).toContain("alfred say");
  // Rien n’est lu pendant que l’agent écrit.
  expect(backend.voice.spoken).toEqual([]);
  await finishTurn(user);
  // Seule la réponse finale est résumée ; « Je regarde ce que contient l’espace. », écrit en chemin, n’est pas lu.
  await waitFor(() => expect(backend.voice.spoken).toEqual(["La page recettes/recettes est prête."]));
  expect(replies(backend)[0]?.args).toMatchObject({
    text: "La page **recettes/recettes** est prête.",
    since: expect.any(Number),
  });

  // Une demande tapée n’est pas lue, et ne part pas avec la consigne vocale.
  await type(backend, user, "Et une page pour les courses");
  expect(JSON.stringify(userMessages(backend)[1])).not.toContain("Demande vocale");
  await finishTurn(user);
  expect(replies(backend)).toHaveLength(1);
  expect(backend.voice.spoken).toHaveLength(1);

  // La phrase donnée par l’agent (`alfred say`) est dite à la place de la réponse écrite, qui reste affichée.
  backend.voice.said = "J’ai ajouté la page des recettes.";
  await dictate(backend, user);
  await finishTurn(user);
  await waitFor(() => expect(backend.voice.spoken.at(-1)).toBe("J’ai ajouté la page des recettes."));
  expect((await screen.findAllByText(/est prête/)).length).toBeGreaterThan(0);

  // Une voix qui ne répond jamais ne bloque ni la conversation ni la demande suivante.
  backend.voice.replyHang = true;
  await dictate(backend, user);
  await finishTurn(user);
  await waitFor(() => expect(replies(backend)).toHaveLength(3));
  await type(backend, user, "Et une page pour le jardin");
});
