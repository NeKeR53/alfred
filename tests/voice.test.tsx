/**
 * La voix dans l’application entière (AP-11) : une demande dictée part comme un message, avec la consigne « Demande
 * vocale » ; à la fin du tour, Alfred dit seulement l’utile (un résumé sûr), jamais toute sa réponse ni ce qu’il a
 * écrit en chemin. Une demande tapée n’est pas lue. La phrase de `alfred say` et une voix qui ne répond jamais :
 * `voiceSay.test.tsx` et `voiceHang.test.tsx`.
 */
import "./support/dom";
import { waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { dictate, finishTurn, openAppWithVoice, replies, type, userMessages } from "./support/voiceTurns";

it("Alfred ne dit que l’utile d’une réponse à une demande dictée, jamais une demande tapée", async () => {
  const { backend, user } = openAppWithVoice();

  await dictate(backend, user);
  const sent = userMessages(backend)[0] as { message: { content: Array<{ text: string }> } };
  const text = sent.message.content[0]?.text ?? "";
  expect(text.startsWith("Ajoute une page pour les recettes")).toBe(true);
  // L’agent apprend que la demande est vocale : il donnera sa phrase à dire par `alfred say`.
  expect(text).toContain("Demande vocale");
  expect(text).toContain("<say>…</say>");
  // … dans sa réponse, sans appeler d’outil (AP-159).
  expect(text).not.toContain("alfred say");
  // Rien n’est lu pendant que l’agent écrit.
  expect(backend.voice.spoken).toEqual([]);
  await finishTurn(user);
  // Seule la réponse finale est résumée ; « Je regarde ce que contient l’espace. », écrit en chemin, n’est pas lu.
  await waitFor(() => expect(backend.voice.spoken).toEqual(["La page recettes/recettes est prête."]));
  expect(replies(backend)[0]?.args).toMatchObject({
    text: "La page **recettes/recettes** est prête.",
    since: expect.any(Number),
    origin: "voice",
  });

  // Une demande tapée n’est pas lue, et ne part pas avec la consigne vocale.
  await type(backend, user, "Et une page pour les courses");
  expect(JSON.stringify(userMessages(backend)[1])).not.toContain("Demande vocale");
  await finishTurn(user);
  await waitFor(() => expect(replies(backend).map((call) => call.args?.origin)).toEqual(["voice", "typed"]));
  expect(backend.voice.spoken).toHaveLength(1);
});
