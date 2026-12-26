/**
 * Harnais, modèle et effort de la fiche d’un agent, appliqués à son fil (AP-135). Le fil note les derniers reçus : la
 * fiche ne le change que lorsqu’elle change ensuite, et un choix fait sous la saisie tient jusque-là.
 */
import type { RosterAgent } from "../roster/store";
import type { Provider } from "./harness";
import type { CardSettings, ConversationHeader } from "./model";

type Sheet = Pick<RosterAgent, "provider" | "model" | "effort">;

export function cardSettingsOf(card: Sheet): CardSettings {
  return {
    ...(card.provider ? { provider: card.provider } : {}),
    ...(card.model ? { model: card.model } : {}),
    ...(card.effort ? { effort: card.effort } : {}),
  };
}

/**
 * Ce qui change dans le fil pour suivre sa fiche ; la fiche n’a pas changé depuis : `null`. `fallback` : harnais par
 * défaut, repris quand la fiche perd le sien.
 */
export function followedCard(
  thread: Pick<ConversationHeader, "provider" | "model" | "effort" | "card">,
  card: Sheet,
  fallback: () => Provider,
): Partial<ConversationHeader> | null {
  const wanted = cardSettingsOf(card);
  const noted = thread.card ?? {};
  if (wanted.provider === noted.provider && wanted.model === noted.model && wanted.effort === noted.effort) return null;
  // Un harnais sur la fiche, ou qu’elle vient de perdre, fixe aussi le modèle et l’effort.
  const whole = Boolean(wanted.provider || noted.provider);
  const model = whole || wanted.model !== noted.model ? wanted.model : thread.model;
  const effort = whole || wanted.effort !== noted.effort ? wanted.effort : thread.effort;
  const provider = wanted.provider ?? (noted.provider ? fallback() : thread.provider);
  return {
    card: wanted,
    provider,
    model,
    effort,
    // Une session reprise sans modèle garde le sien : le retour au modèle par défaut en ouvre une neuve.
    ...(thread.model && !model ? { sessionId: undefined } : {}),
  };
}
