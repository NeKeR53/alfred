/** SDK : canaux. */

import { useCallback, useEffect, useState } from "react";
import { request } from "./bridge";

// --- Canaux (flux et WebSocket ouverts par un connecteur) ------------------------------------------------------

export interface ChannelEvent {
  /** Rang de l’événement, croissant ; à passer en `after` pour lire la suite. */
  seq: number;
  /** `data` : un message ; `close` : fin normale (`data` dit pourquoi) ; `error` : fin sur une erreur. */
  type: "data" | "close" | "error";
  /** Texte, ou base64 si `base64` est vrai. */
  data?: string;
  base64?: boolean;
  /** SSE : nom et identifiant de l’événement. */
  event?: string;
  id?: string;
  /** Journaux Docker et outil suivi par `cli` avec `channel` : `stdout` ou `stderr`. */
  stream?: "stdout" | "stderr" | "stdin";
}

export interface ChannelRead {
  events: ChannelEvent[];
  /** Dernier rang lu, à repasser en `after`. */
  next: number;
  closed: boolean;
  reason: string | null;
  /** Événements oubliés faute de lecture (au-delà de 5 000 ou 4 Mo gardés). */
  dropped: number;
  /** `progress` : canal ouvert par le code du module (`alfred.channels.open` en Python). */
  kind: "stream" | "socket" | "progress";
}

/**
 * Canal ouvert par une fonction du connecteur (`client(id).stream` ou `client(id).socket`), lu et écrit par la page
 * sans jamais joindre le service. Seul le module qui l’a ouvert le lit.
 */
export const channels = {
  /** Événements après `after` ; `wait` : attendre jusqu’à ce nombre de secondes (25 au plus) qu’il en arrive. */
  read(channel: string, options: { after?: number; wait?: number } = {}): Promise<ChannelRead> {
    return request("channels.read", { channel, ...options });
  },
  /** Envoie un message par le WebSocket du canal : du texte, ou `{ data }` en base64 ; 64 Kio au plus. */
  write(channel: string, message: string | { data: string }): Promise<void> {
    return request<void>("channels.write", {
      channel,
      ...(typeof message === "string" ? { text: message } : { data: message.data }),
    });
  },
  close(channel: string): Promise<void> {
    return request<void>("channels.close", { channel });
  },
};

export interface ChannelState {
  /** Événements `data` reçus, les plus anciens oubliés au-delà de `keep`. */
  events: ChannelEvent[];
  closed: boolean;
  /** Raison de la fin, ou erreur de lecture. */
  reason: string | null;
  error: Error | undefined;
  write: (message: string | { data: string }) => Promise<void>;
  close: () => Promise<void>;
}

/**
 * Lit un canal tant que la page est affichée : `useChannel(id)` rend ses événements au fil de l’eau et se ferme avec
 * la page. `id` nul : rien n’est lu (canal pas encore ouvert).
 */
export function useChannel(channel: string | null | undefined, options: { keep?: number } = {}): ChannelState {
  const keep = options.keep ?? 2000;
  type Seen = { events: ChannelEvent[]; closed: boolean; reason: string | null; error?: Error };
  const [state, setState] = useState<Seen>({ events: [], closed: false, reason: null });
  useEffect(() => {
    setState({ events: [], closed: false, reason: null });
    if (!channel) return;
    let active = true;
    void (async () => {
      let after = 0;
      while (active) {
        try {
          const read = await channels.read(channel, { after, wait: 20 });
          if (!active) return;
          after = read.next;
          const data = read.events.filter((event) => event.type === "data");
          setState((current) => ({
            events: data.length ? [...current.events, ...data].slice(-keep) : current.events,
            closed: read.closed,
            reason: read.reason,
          }));
          if (read.closed) return;
        } catch (error) {
          if (active)
            setState((current) => ({
              ...current,
              closed: true,
              error: error instanceof Error ? error : new Error(String(error)),
            }));
          return;
        }
      }
    })();
    return () => {
      active = false;
    };
  }, [channel, keep]);
  const write = useCallback(
    (message: string | { data: string }) =>
      channel ? channels.write(channel, message) : Promise.reject(new Error("Aucun canal ouvert.")),
    [channel],
  );
  const close = useCallback(() => (channel ? channels.close(channel) : Promise.resolve()), [channel]);
  return { events: state.events, closed: state.closed, reason: state.reason, error: state.error, write, close };
}
