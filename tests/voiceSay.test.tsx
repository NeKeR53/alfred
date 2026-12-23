/**
 * La voix dans l’application entière (AP-11), suite de `voice.test.tsx` : la phrase donnée par l’agent (`alfred say`)
 * est dite à la place de la réponse écrite.
 */
import "./support/dom";
import { screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { dictate, finishTurn, openAppWithVoice } from "./support/voiceTurns";

it("la phrase de `alfred say` est dite à la place de la réponse, qui reste affichée", async () => {
  const { backend, user } = openAppWithVoice();

  backend.voice.said = "J’ai ajouté la page des recettes.";
  await dictate(backend, user);
  await finishTurn(user);
  await waitFor(() => expect(backend.voice.spoken.at(-1)).toBe("J’ai ajouté la page des recettes."));
  expect((await screen.findAllByText(/est prête/)).length).toBeGreaterThan(0);
});
