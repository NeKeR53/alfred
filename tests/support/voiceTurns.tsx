/**
 * Tours de conversation dictés ou tapés dans l’application entière, pour les tests de la voix (AP-11). Les événements
 * du faux cœur n’atteignent que le premier test d’un fichier : un parcours par fichier (`voice.test.tsx`,
 * `voiceSay.test.tsx`, `voiceHang.test.tsx`), deux tours au plus, pour tenir dans le délai d’un test sur le runner Windows de la CI.
 */
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect } from "vitest";
import { App } from "../../src/App";
import { renderWithSocle as render } from "../../src/features/space/sections.test-helper";
import { FakeBackend } from "./fakeBackend";
import { builtModules } from "./fixtures";

type User = ReturnType<typeof userEvent.setup>;

/** L’application ouverte sur un espace, avec une voix configurée qui transcrit une demande. */
export function openAppWithVoice() {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  backend.voice.configured = true;
  backend.voice.transcript = "Ajoute une page pour les recettes";
  const user = userEvent.setup();
  render(<App />);
  return { backend, user };
}

export async function finishTurn(user: User) {
  // ChoicePrompt : la carte est nommée par l’action à autoriser, sa marque dit « Autorisation demandée ».
  const approval = (await screen.findByRole("img", { name: "Autorisation demandée" })).closest<HTMLElement>(
    "section",
  ) as HTMLElement;
  await user.click(within(approval).getByRole("option", { name: /Autoriser/ }));
  const card = await screen.findByRole("form", { name: "Emplacement de la nouvelle page" });
  await user.click(within(card).getByRole("radio", { name: "Nouvelle entrée du menu de gauche" }));
  await user.click(within(card).getByRole("button", { name: "Placer la page" }));
  // Le tour est fini : l’arrêt a rendu sa place à l’envoi.
  await waitFor(() => expect(screen.queryByRole("button", { name: "Arrêter" })).toBeNull());
}

/** Fins de tour données au cœur, avec l’origine de la demande : lui seul choisit ce qui se dit. */
export const replies = (backend: FakeBackend) => backend.calls.filter((call) => call.command === "voice.reply.speak");
export const userMessages = (backend: FakeBackend) =>
  backend.agent.written.filter((message) => message.type === "user");

export async function dictate(backend: FakeBackend, user: User) {
  const before = userMessages(backend).length;
  await user.click(await screen.findByRole("button", { name: "Dicter un message" }));
  const stop = await screen.findByRole("button", { name: "Terminer la dictée et envoyer" });
  expect(screen.getByRole("textbox", { name: /^Message à / })).toHaveAttribute("aria-placeholder", "Je vous écoute…");
  await user.click(stop);
  await waitFor(() => expect(userMessages(backend)).toHaveLength(before + 1));
}

export async function type(backend: FakeBackend, user: User, text: string) {
  const before = userMessages(backend).length;
  await user.type(screen.getByRole("textbox", { name: /^Message à / }), text);
  await user.click(screen.getByRole("button", { name: "Envoyer" }));
  await waitFor(() => expect(userMessages(backend)).toHaveLength(before + 1));
}
