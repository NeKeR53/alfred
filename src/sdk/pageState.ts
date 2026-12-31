/** SDK : conversation montrée, sélection et état gardé de la page. */

import { type Dispatch, type SetStateAction, useEffect, useRef, useState } from "react";
import { request } from "./bridge";
import { usePageContext } from "./page";

/**
 * Vue de conversation : les données que l’agent a passées (`alfred view open module/vue --data '{…}'`), à jour à chaque
 * nouvel envoi et gardées avec la conversation ; `undefined` tant que rien n’est reçu, `null` sans données.
 */
export function useConversationView<T = Record<string, unknown>>(): {
  conversation: string | null;
  data: T | null | undefined;
} {
  const context = usePageContext();
  return {
    conversation: context?.conversation?.id ?? null,
    data: context ? ((context.selection ?? null) as T | null) : undefined,
  };
}

/** Vue de conversation : agir sur la conversation, sur un geste de l’utilisateur. */
export const conversation = {
  /**
   * Envoie `text` à l’agent, au nom de l’utilisateur, comme s’il l’avait tapé (« Refais la diapositive 3 »). Réservé à
   * une vue de conversation, et à une action de l’utilisateur ; le message est marqué « depuis la vue ».
   */
  send(text: string): Promise<void> {
    return request("conversation.send", { text });
  },
};

/**
 * Sélection publiée par la page (`shell.publish`), pour son panneau de droite : l’objet choisi dans la liste,
 * `undefined` tant que rien n’est reçu, `null` quand la page ne sélectionne rien.
 */
export function useSelection<T = unknown>(): T | null | undefined {
  const context = usePageContext();
  return context ? ((context.selection ?? null) as T | null) : undefined;
}

// --- État retenu de la page ------------------------------------------------------------------------------------

let keptState: Record<string, unknown> | null = null;

/** Réservé à l’hôte du cadre : l’état retenu par Alfred pour la page, reçu avant son premier affichage. */
export function initPageState(initial: Record<string, unknown>) {
  keptState = initial;
}

/**
 * Comme `useState`, mais Alfred retient la valeur quand on quitte la page et la rend quand on y revient (vue, onglet,
 * ligne ouverte, période choisie). La clé est propre à la page ; la valeur tient en JSON et reste petite. Hors d’un
 * cadre de page (tests), c’est un `useState`.
 */
export function usePageState<T>(key: string, initial: T | (() => T)): [T, Dispatch<SetStateAction<T>>] {
  const [value, setValue] = useState<T>(() => {
    if (keptState && key in keptState) return keptState[key] as T;
    return typeof initial === "function" ? (initial as () => T)() : initial;
  });
  const first = useRef(true);
  useEffect(() => {
    // La valeur de départ est déjà connue d’Alfred (ou c’est la valeur par défaut) : rien à envoyer.
    if (first.current) {
      first.current = false;
      return;
    }
    if (!keptState) return;
    keptState[key] = value;
    void request("shell.state.set", { key, value }).catch(() => undefined);
  }, [key, value]);
  return [value, setValue];
}
