/** SDK : messages entre le cadre isolé et la coquille : requêtes, réponses, événements. */

import { ALFRED_MESSAGE, type FrameEvent, type FrameRequest, isFrameMessage } from "./protocol";

export class AlfredSdkError extends Error {
  detail?: unknown;
  constructor(message: string, detail?: unknown) {
    super(message);
    this.name = "AlfredSdkError";
    this.detail = detail;
  }
}

type Settle = { resolve: (value: unknown) => void; reject: (error: Error) => void };
const pending = new Map<string, Settle>();
const eventHandlers = new Map<string, Set<(payload: unknown) => void>>();
let sequence = 0;
let listening = false;

function listen() {
  if (listening) return;
  listening = true;
  window.addEventListener("message", (event) => {
    if (event.source !== window.parent || !isFrameMessage(event.data)) return;
    const message = event.data;
    if (message.kind === "response") {
      const settle = pending.get(message.id);
      if (!settle) return;
      pending.delete(message.id);
      if (message.error) settle.reject(new AlfredSdkError(message.error.message, message.error.detail));
      else settle.resolve(message.result);
    } else if (message.kind === "event") {
      for (const handler of eventHandlers.get(message.name) ?? []) handler(message.payload);
    }
  });
}

/** Appel bas niveau ; préférer les fonctions nommées ci-dessous. */
export function request<Result = unknown>(method: string, params: unknown = {}): Promise<Result> {
  listen();
  sequence += 1;
  const id = `r${sequence}`;
  const message: FrameRequest = { alfred: ALFRED_MESSAGE, kind: "request", id, method, params };
  return new Promise<Result>((resolve, reject) => {
    pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
    window.parent.postMessage(message, "*");
  });
}

/** Signale un événement à la coquille (réservé à l’hôte du cadre). */
export function emitToShell(name: string, payload: unknown = null) {
  const message: FrameEvent = { alfred: ALFRED_MESSAGE, kind: "event", name, payload };
  window.parent.postMessage(message, "*");
}

/** Écoute un événement de la coquille ; renvoie la fonction de désabonnement. */
export function onShellEvent(name: string, handler: (payload: unknown) => void): () => void {
  listen();
  const handlers = eventHandlers.get(name) ?? new Set();
  handlers.add(handler);
  eventHandlers.set(name, handlers);
  return () => {
    handlers.delete(handler);
  };
}
