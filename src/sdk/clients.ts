/** SDK : clients de services. */

import { request } from "./bridge";
import type { FileInfo } from "./files";

// --- Clients déclarés ------------------------------------------------------------------------------------------

export interface ClientRequest {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD";
  /** Chemin relatif à l’adresse de base du client, par exemple « /rest/api/2/issue/ABC-1 ». */
  path: string;
  query?: Record<string, string | number | boolean>;
  headers?: Record<string, string>;
  /** Objet envoyé en JSON, ou chaîne envoyée telle quelle. Un seul de `body`, `form`, `multipart` et `file`. */
  body?: unknown;
  /** Formulaire `application/x-www-form-urlencoded`. */
  form?: Record<string, string | number | boolean>;
  /** Formulaire `multipart/form-data` : champs texte et fichiers du module (pièces jointes), 2 Go au plus. */
  multipart?: MultipartPart[];
  /** Identifiant d’un fichier du module, envoyé tel quel avec son type (dépôt d’un artefact par `PUT`), 2 Go au plus. */
  file?: string;
  /**
   * Forme de `body` dans la réponse : `"auto"` (JSON décodé, sinon texte), `"text"`, ou `"base64"` pour un petit
   * binaire (5 Mo au plus ; au-delà, `download`).
   */
  responseType?: "auto" | "text" | "base64";
  /**
   * Lecture (`GET`, `HEAD`) : garder la réponse réussie ce nombre de secondes (un jour au plus) et la resservir
   * sans rappeler le service. À défaut, la durée `cache` du besoin dans `module.json`.
   */
  cache?: number;
  /**
   * Remplacer les références de secret du corps (`body`, `form`) par leurs valeurs, en natif. Admis seulement vers
   * un chemin que le client déclare scellé (`sealed`), avec des références lues par ce module sur le même service
   * (recopie d’une valeur d’un coffre vers un autre compte). Sans lui, une référence dans le corps est refusée.
   */
  sealed?: boolean;
}

/** Partie d’un envoi `multipart` : un champ texte, ou un fichier du module (`file` : son identifiant). */
export type MultipartPart =
  | { name: string; value: string | number | boolean }
  | { name: string; file: string; filename?: string; mime?: string };

/** Requête d’un téléchargement, d’un flux ou d’un WebSocket : comme `ClientRequest`, sans cache. */
export type ClientTransferRequest = Omit<ClientRequest, "path" | "cache" | "responseType">;

/** Options d’un téléchargement : celles d’une requête, et où vont les octets. */
export type ClientDownloadRequest = ClientTransferRequest & {
  /** Nom du fichier ; à défaut, celui que donne le service, puis le dernier segment du chemin. */
  name?: string;
  /**
   * Octets dans un fichier temporaire de l’espace (`temporary.path`) au lieu des fichiers du module : le code le
   * déplace où il veut (un script Python), il est retiré après un jour.
   */
  temporary?: boolean;
  /** Taille au-delà de laquelle le téléchargement est abandonné, en octets (2 Go au plus). */
  maxSize?: number;
};

/** Fichier temporaire d’un téléchargement `temporary: true`. */
export interface TemporaryDownload {
  /** Chemin absolu du fichier, à déplacer. */
  path: string;
  name: string;
  mime: string;
  size: number;
  sha256: string;
}

export interface ClientDownload {
  status: number;
  ok: boolean;
  headers: Record<string, string>;
  /** Le fichier rangé dans les fichiers du module ; `null` si le service a répondu par une erreur ou avec `temporary`. */
  file: FileInfo | null;
  /** Avec `temporary: true` : le fichier temporaire ; `null` si le service a répondu par une erreur. */
  temporary?: TemporaryDownload | null;
  /** Réponse du service quand `ok` est faux (JSON décodé, sinon texte). */
  body?: unknown;
}

export interface ClientChannel {
  status: number;
  ok: boolean;
  headers: Record<string, string>;
  /** Identifiant du canal, à passer à la page ; `null` si le service a répondu par une erreur. */
  channel: string | null;
  /** Réponse du service quand `ok` est faux. */
  body?: unknown;
  /** Flux : découpage retenu. */
  format?: "lines" | "sse" | "docker" | "raw";
  /** WebSocket : sous-protocole accepté par le service. */
  protocol?: string | null;
}

export interface ClientResponse<Body = unknown> {
  status: number;
  ok: boolean;
  headers: Record<string, string>;
  /** JSON décodé quand la réponse en est, sinon le texte. */
  body: Body;
  /** Réponse resservie par le cache d’Alfred, et son âge en secondes. */
  cached?: boolean;
  cacheAge?: number;
}

/** Instance d’un client : un compte ou une installation du service, ajoutée par l’utilisateur dans les Réglages. */
export interface ClientInstance {
  id: string;
  label: string;
  /** Instance utilisée quand une requête n’en nomme pas. */
  default: boolean;
}

export interface ClientOptions {
  /** Instance à appeler ; à défaut, celle par défaut. */
  instance?: string;
}

/** Paramètres non secrets du compte appelé (royaume, montage, endpoint), saisis par l’utilisateur avec le compte. */
export interface ClientParams {
  /** Compte dont viennent les paramètres. */
  instance: string;
  params: Record<string, string>;
}

/**
 * Client déclaré dans l’espace, **pour les fonctions du connecteur seulement** : une requête venue d’une page ou d’un
 * panneau est refusée (la page appelle la fonction avec `functions.call`). Alfred exécute la requête et y ajoute
 * l’authentification : la fonction ne voit jamais le secret et ne peut joindre que l’adresse de base de l’instance
 * appelée. `instances()` reste permis aux pages, pour proposer un choix de compte.
 */
export function client(id: string, options: ClientOptions = {}) {
  const instance = options.instance;
  const send = <Body>(call: ClientRequest) =>
    request<ClientResponse<Body>>("clients.request", { client: id, ...call, ...(instance ? { instance } : {}) });
  return {
    request: send,
    get: <Body = unknown>(path: string, query?: ClientRequest["query"], options: { cache?: number } = {}) =>
      send<Body>({ method: "GET", path, query, ...options }),
    post: <Body = unknown>(path: string, body?: unknown) => send<Body>({ method: "POST", path, body }),
    put: <Body = unknown>(path: string, body?: unknown) => send<Body>({ method: "PUT", path, body }),
    patch: <Body = unknown>(path: string, body?: unknown) => send<Body>({ method: "PATCH", path, body }),
    delete: <Body = unknown>(path: string) => send<Body>({ method: "DELETE", path }),
    /**
     * Télécharge en flux dans les fichiers du module (2 Go au plus), avec son SHA-256, sans passer par la fonction.
     * `name` : nom du fichier ; à défaut, celui que donne le service, puis le dernier segment du chemin.
     * `temporary: true` : dans un fichier temporaire (`temporary.path`) ; `maxSize` : taille maximale en octets.
     * Une redirection vers un hôte de `redirectHosts` du client est suivie, sans l’authentification.
     */
    download: (path: string, options: ClientDownloadRequest = {}) =>
      request<ClientDownload>("clients.download", { client: id, path, ...options, ...(instance ? { instance } : {}) }),
    /**
     * Ouvre une réponse en continu (SSE, journal suivi, journaux Docker) et rend l’identifiant de son canal, que la
     * page lit par `channels.read` ou `useChannel`. `format` : `"auto"` (d’après le type de la réponse), `"lines"`,
     * `"sse"`, `"docker"` ou `"raw"` (morceaux en base64).
     */
    stream: (
      path: string,
      options: ClientTransferRequest & { format?: "auto" | "lines" | "sse" | "docker" | "raw" } = {},
    ) => request<ClientChannel>("clients.stream", { client: id, path, ...options, ...(instance ? { instance } : {}) }),
    /**
     * Ouvre un WebSocket vers le compte (`wss://` pour une adresse `https://`) et rend l’identifiant de son canal,
     * que la page lit et écrit (`channels.write`). `headers` peut porter `Sec-WebSocket-Protocol`.
     */
    socket: (path: string, options: Pick<ClientTransferRequest, "query" | "headers"> = {}) =>
      request<ClientChannel>("clients.socket", { client: id, path, ...options, ...(instance ? { instance } : {}) }),
    /** Oublie les réponses de ce client gardées pour le module (après une écriture, pour relire à jour). */
    clearCache: () => request<{ cleared: number }>("clients.clearCache", { client: id }),
    /** Instances du client, la première étant celle par défaut. */
    instances: () => request<ClientInstance[]>("clients.instances", { client: id }),
    /**
     * Paramètres non secrets du compte que viserait une requête (`realm`, `mount`…), déclarés par sa méthode
     * (`methods[].params`). `{realm}` dans un chemin de requête est d’ailleurs remplacé d’office.
     */
    params: () => request<ClientParams>("clients.params", { client: id, ...(instance ? { instance } : {}) }),
  };
}
