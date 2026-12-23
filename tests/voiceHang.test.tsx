/**
 * La voix dans l’application entière (AP-11), suite de `voice.test.tsx` : une voix qui ne répond jamais ne bloque rien.
 * Un fichier à part : les événements du faux cœur n’atteignent que le premier essai d’un fichier.
 */
import "./support/dom";
import { waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { dictate, finishTurn, openAppWithVoice, replies, type } from "./support/voiceTurns";

it("une voix qui ne répond jamais ne bloque ni la conversation ni la demande suivante", async () => {
  const { backend, user } = openAppWithVoice();

  backend.voice.replyHang = true;
  await dictate(backend, user);
  await finishTurn(user);
  await waitFor(() => expect(replies(backend)).toHaveLength(1));
  await type(backend, user, "Et une page pour le jardin");
});
