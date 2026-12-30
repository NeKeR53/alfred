/**
 * Les phrases dites d’une conversation, rendues à leurs réponses (AP-153) : une phrase sans marque `<say>` garde son
 * haut-parleur après la phrase suivante et après un redémarrage.
 *
 * Chemin de chargement : le relevé s’affiche tout de suite ; le journal se lit après, une fois par conversation, puis à
 * chaque phrase dite (`voice:said`). Une lecture en panne garde les phrases déjà lues.
 */
import { useStore } from "zustand";
import { createDomainStore, storeFamily, useRetain } from "../../shell/domainStore";
import { type HeardPhrase, saidPhrases } from "./core";
import { useVoice } from "./store";

export const heardStore = storeFamily((conversation: string) =>
  createDomainStore<HeardPhrase[]>({
    name: `voice.reply.said:${conversation}`,
    read: async () => {
      const phrases = await saidPhrases(conversation);
      return Array.isArray(phrases) ? phrases : [];
    },
    events: ["voice:said"],
    accept: (_, payload) => (payload as { conversation?: string }).conversation === conversation,
  }),
);

/** Réponses finies avant la phrase, au plus, où la chercher : la voix suit sa réponse de près. */
const LOOK_BACK = 3;

/** Le texte que la conversation montre : sans liens ni mise en forme (comme le surlignage de Socle). */
const readable = (text: string) =>
  text
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\*|__|~~|`/g, "")
    .replace(/\s+/g, " ");

/** La phrase dite, et la même sans le nom de l’agent qui l’ouvre (« T3 Code : … », AP-64). */
function candidates(phrase: string): string[] {
  const named = phrase.indexOf(" : ");
  return named > 0 ? [phrase, phrase.slice(named + 3)] : [phrase];
}

/**
 * La phrase de chaque réponse : la dernière finie avant l’heure où elle s’est dite et qui la contient. `replyOf` rend le
 * texte affiché de la réponse d’un tour ; il n’est lu que pour les quelques tours qui précèdent une phrase.
 */
export function placeHeard<T extends { id: string; endedAt?: number | undefined }>(
  turns: readonly T[],
  heard: readonly Pick<HeardPhrase, "at" | "phrase">[],
  replyOf: (turn: T) => string | undefined,
): Map<string, string> {
  const placed = new Map<string, string>();
  for (const { at, phrase } of heard) {
    let left = LOOK_BACK;
    for (let index = turns.length - 1; index >= 0 && left > 0; index -= 1) {
      const turn = turns[index];
      if (!turn || turn.endedAt === undefined || turn.endedAt > at) continue;
      const reply = replyOf(turn);
      if (reply === undefined) continue;
      left -= 1;
      const text = readable(reply);
      const found = candidates(phrase).find((candidate) => text.includes(readable(candidate)));
      if (found === undefined) continue;
      placed.set(turn.id, found);
      break;
    }
  }
  return placed;
}

const NOTHING: readonly HeardPhrase[] = [];

/** La phrase entendue de chaque tour de la conversation, celle qui se dit en ce moment comprise. */
export function useHeard<T extends { id: string; endedAt?: number | undefined }>(
  conversation: string,
  turns: readonly T[],
  replyOf: (turn: T) => string | undefined,
): Map<string, string> {
  const store = heardStore(conversation);
  useRetain(store);
  const past = useStore(store.useStore, (state) => state.data) ?? NOTHING;
  const live = useVoice((state) => (state.said?.conversation === conversation ? state.said.phrase : undefined));
  // Déjà au journal, la phrase en cours y garde son heure : elle ne marque pas une réponse plus récente.
  const fresh = live !== undefined && !past.some(({ phrase }) => candidates(phrase).includes(live));
  return placeHeard(turns, fresh ? [...past, { at: Number.POSITIVE_INFINITY, phrase: live }] : past, replyOf);
}
