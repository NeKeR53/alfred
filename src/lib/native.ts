/**
 * Accès au backend d’Alfred. Dans la fenêtre Tauri, les commandes passent par l’IPC ; dans un navigateur de test
 * (développement uniquement), elles passent par le pont HTTP du même backend, si bien que les deux exercent le
 * même code natif.
 */

import { messages } from "../i18n";

export interface NativeError {
  message: string;
  detail?: unknown;
}

export class AlfredError extends Error {
  detail?: unknown;
  constructor(error: NativeError) {
    super(error.message);
    this.name = "AlfredError";
    this.detail = error.detail;
  }
}

/**
 * Pont HTTP de développement : celui de l’Alfred de développement (port fixe 14731), ou, avec `?bridge=<port>` dans
 * l’adresse, celui d’un autre Alfred de développement (identifiant à part, données vierges), retenu pour l’onglet.
 */
const DEV_BRIDGE = (() => {
  const fallback = "http://127.0.0.1:14731";
  try {
    const asked = new URLSearchParams(window.location.search).get("bridge");
    if (asked && /^\d{2,5}$/.test(asked)) window.sessionStorage.setItem("alfred.devBridge", asked);
    const port = window.sessionStorage.getItem("alfred.devBridge");
    return port && /^\d{2,5}$/.test(port) ? `http://127.0.0.1:${port}` : fallback;
  } catch {
    return fallback;
  }
})();

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export const inTauri = typeof window !== "undefined" && window.__TAURI_INTERNALS__ !== undefined;

export function toError(error: unknown): AlfredError {
  if (error instanceof AlfredError) return error;
  if (error && typeof error === "object" && "message" in error) return new AlfredError(error as NativeError);
  return new AlfredError({ message: typeof error === "string" ? error : messages().shell.page.unexpectedError });
}

/**
 * Au démarrage, la coquille affiche le dernier espace connu pendant que le cœur le rouvre (`space.restore`). Les
 * commandes qui lisent l’espace attendent sa réouverture ; celles du démarrage lui-même passent.
 */
let spaceReopening: Promise<void> | undefined;
const beforeSpace = new Set([
  "app.info",
  "space.restore",
  "space.snapshot",
  "settings.get",
  "settings.getMany",
  "settings.set",
  "themes.list",
  "ui.waiting",
]);

/** Retient les commandes de l’espace jusqu’à la fin de `reopened`, réussie ou non. */
export function holdUntilSpaceReopened(reopened: Promise<unknown>) {
  const release = () => {
    if (spaceReopening === gate) spaceReopening = undefined;
  };
  const gate = reopened.then(release, release);
  spaceReopening = gate;
}

export async function invoke<Result = unknown>(command: string, args: Record<string, unknown> = {}): Promise<Result> {
  if (spaceReopening && !beforeSpace.has(command)) await spaceReopening;
  if (inTauri) {
    const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
    try {
      return await tauriInvoke<Result>("alfred_invoke", { command, args });
    } catch (error) {
      throw toError(error);
    }
  }
  let response: Response;
  try {
    response = await fetch(`${DEV_BRIDGE}/__dev/invoke`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ command, args }),
    });
  } catch {
    throw new AlfredError({ message: messages().shell.page.backendUnreachable });
  }
  const body = (await response.json()) as { ok?: Result; error?: NativeError };
  if (body.error) throw new AlfredError(body.error);
  return body.ok as Result;
}

/**
 * Ouvre une page de l’espace (`module/page`, ou `module/page@instance`) seule dans sa propre fenêtre, ou ramène au
 * premier plan celle qui l’affiche déjà. Seulement dans l’application : un navigateur de test n’a qu’une fenêtre.
 */
/** Fenêtre ouverte sur un élément précis : ses paramètres (lus par la page), sa clé et le titre de l’élément. */
export interface PageWindowOptions {
  params?: Record<string, unknown>;
  key?: string;
  title?: string;
}

export async function openPageWindow(reference: string, options: PageWindowOptions = {}): Promise<void> {
  if (!inTauri) throw new AlfredError({ message: messages().shell.page.pageWindowsAppOnly });
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  try {
    await tauriInvoke("alfred_open_window", {
      reference,
      params: options.params ?? null,
      key: options.key ?? null,
      title: options.title ?? null,
    });
  } catch (error) {
    throw toError(error);
  }
}

interface NativeEvent {
  name: string;
  payload: unknown;
}

type Listener = (event: NativeEvent) => void;
const listeners = new Set<Listener>();
let started = false;

/** Demandes du cœur (accord, question d’agent, fonction à exécuter…) reçues ici et pas encore tranchées. */
const asked = new Set<string>();
/** Par relecture en cours, les demandes tranchées depuis son départ : sa réponse peut encore les contenir. */
const settled = new Set<Set<string>>();

function publish(event: NativeEvent) {
  const id = requestIdOf(event);
  if (id && event.name === "ui:resolved") {
    asked.delete(id);
    for (const during of settled) during.add(id);
  } else if (id) {
    // Déjà rendue par une relecture : l’événement, encore en route, ne la pose pas une seconde fois.
    if (asked.has(id)) return;
    asked.add(id);
  }
  for (const listener of [...listeners]) listener(event);
}

function requestIdOf(event: NativeEvent): string | undefined {
  const id = (event.payload as { requestId?: unknown } | null | undefined)?.requestId;
  return typeof id === "string" ? id : undefined;
}

/** Demande reçue autrement que par un événement (`ui.waiting` à l’ouverture) : la relecture ne l’annonce pas deux fois. */
export function noteRequest(requestId: string) {
  asked.add(requestId);
}

/**
 * Des événements ont été perdus : les demandes encore en attente que cette interface n’a pas reçues lui sont annoncées,
 * et celles tranchées sans qu’elle l’ait su sont retirées. Une demande déjà reçue n’est pas annoncée une seconde fois.
 */
export async function catchUpRequests(): Promise<void> {
  const before = [...asked];
  const during = new Set<string>();
  settled.add(during);
  try {
    const waiting = await invoke<NativeEvent[] | null>("ui.waiting");
    if (!Array.isArray(waiting)) return;
    const ids = new Set(waiting.map(requestIdOf));
    for (const id of before)
      if (!ids.has(id) && asked.has(id)) publish({ name: "ui:resolved", payload: { requestId: id } });
    for (const event of waiting) {
      const id = requestIdOf(event);
      if (id && !asked.has(id) && !during.has(id)) publish(event);
    }
  } finally {
    settled.delete(during);
  }
}

async function start() {
  if (started) return;
  started = true;
  if (inTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    await listen<NativeEvent>("alfred:event", (event) => publish(event.payload));
    return;
  }
  const source = new EventSource(`${DEV_BRIDGE}/__dev/events`);
  source.onmessage = (message) => publish(JSON.parse(message.data) as NativeEvent);
}

/** S’abonne aux événements du backend ; renvoie la fonction de désabonnement. */
export function onNativeEvent(name: string, handler: (payload: unknown) => void): () => void {
  const listener: Listener = (event) => {
    if (event.name === name) handler(event.payload);
  };
  listeners.add(listener);
  void start();
  return () => {
    listeners.delete(listener);
  };
}

/** Adresse de base des cadres isolés (pages, panneaux, fonctions). */
export function frameBase(pageBase: string): string {
  return inTauri ? pageBase : `${DEV_BRIDGE}/__page`;
}

/** Ouvre une adresse web dans le navigateur du système. */
export async function openExternal(url: string): Promise<void> {
  if (inTauri) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  } else {
    window.open(url, "_blank", "noopener");
  }
}

/**
 * Suit un lien d’un contenu : l’application installée qui prend cette adresse (Prime Video, une réunion…), sinon le
 * navigateur (AP-166). Une connexion à un service passe par `openExternal` : elle reste dans le navigateur.
 */
export const openLink = (url: string): Promise<void> =>
  inTauri ? invoke<void>("links.open", { url }) : openExternal(url);

/** Fait choisir un dossier à l’utilisateur ; `null` s’il annule. Hors de la fenêtre Tauri, aucun sélecteur natif. */
export async function pickFolder(title: string): Promise<string | null> {
  if (!inTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({ directory: true, multiple: false, title });
  return typeof selected === "string" ? selected : null;
}

/** Fait choisir un fichier à l’utilisateur ; `null` s’il annule. Hors de la fenêtre Tauri, aucun sélecteur natif. */
export async function pickFile(title: string): Promise<string | null> {
  if (!inTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({ directory: false, multiple: false, title });
  return typeof selected === "string" ? selected : null;
}

/** Fait choisir un ou plusieurs fichiers ; liste vide s’il annule. `extensions` filtre (« pdf », « png »…). */
export async function pickFiles(
  title: string,
  options: { multiple?: boolean; extensions?: string[] } = {},
): Promise<string[]> {
  if (!inTauri) return [];
  const { open } = await import("@tauri-apps/plugin-dialog");
  const filters = options.extensions?.length
    ? [{ name: messages().shell.page.acceptedFiles, extensions: options.extensions }]
    : undefined;
  const selected = await open({ directory: false, multiple: Boolean(options.multiple), title, filters });
  if (Array.isArray(selected)) return selected;
  return typeof selected === "string" ? [selected] : [];
}

/** Fait choisir où enregistrer un fichier ; `null` s’il annule. Hors de la fenêtre Tauri, aucun sélecteur natif. */
export async function pickSaveFile(title: string, defaultPath?: string): Promise<string | null> {
  if (!inTauri) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  const selected = await save({ title, defaultPath });
  return typeof selected === "string" ? selected : null;
}

/**
 * Notification du système pour une notification d’Alfred : Rust ne l’envoie que si aucune fenêtre d’Alfred n’a le
 * focus (sinon la surimpression suffit). Dit si elle est partie ; hors de la fenêtre Tauri, jamais.
 */
export async function notifySystem(title: string, body?: string): Promise<boolean> {
  if (!inTauri) return false;
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  try {
    return await tauriInvoke<boolean>("alfred_notify_system", { title, body: body ?? null });
  } catch (error) {
    throw toError(error);
  }
}
