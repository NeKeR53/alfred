/**
 * La voix dans l’application entière (AP-11), suite de `voice.test.tsx` : la phrase donnée par l’agent (`alfred say`)
 * est dite à la place de la réponse écrite, et une voix qui ne répond jamais ne bloque rien.
 */
import "./support/dom";
import { screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { dictate, finishTurn, openAppWithVoice, replies, type } from "./support/voiceTurns";

it("la phrase de `alfred say` est dite à la place de la réponse, et une voix muette ne bloque rien", async () => {
  const { backend, user } = openAppWithVoice();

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
  await waitFor(() => expect(replies(backend)).toHaveLength(2));
  await type(backend, user, "Et une page pour le jardin");
});
