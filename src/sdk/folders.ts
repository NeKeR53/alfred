/** SDK : dossiers choisis par l’utilisateur. */

import { AlfredSdkError, onShellEvent, request } from "./bridge";

// --- Dossiers du poste et Git local ---------------------------------------------------------------------------

/** Dossier du poste accordé au module (ses pages, ses panneaux et ses fonctions). */
export interface Folder {
  /** Identifiant stable dans le module, à garder en base : c’est lui que nomment les appels. */
  id: string;
  /** Chemin absolu sur le poste. */
  path: string;
  label: string;
  grantedAt: string;
  grantedBy: "user" | "agent";
}

export interface FolderEntry {
  /** Relatif au dossier accordé, avec des `/`. */
  path: string;
  name: string;
  kind: "file" | "dir" | "link";
  size: number;
  modifiedAt: string | null;
}

/**
 * Dossiers du poste que l’utilisateur a accordés au module. Chaque `path` est relatif au dossier et n’en sort pas
 * (ni `..`, ni lien symbolique) ; rien ne s’écrit dans `.git`. 20 Mo par fichier.
 */
export const folders = {
  /** Fait choisir un dossier à l’utilisateur et l’accorde au module (page ou panneau) ; `null` s’il annule. */
  pick(options: { title?: string; label?: string } = {}): Promise<Folder | null> {
    return request("folders.pick", options);
  },
  list(): Promise<Folder[]> {
    return request("folders.list");
  },
  get(folder: string): Promise<Folder> {
    return request("folders.get", { folder });
  },
  /** Retire l’accord (les fichiers restent sur le disque). */
  forget(folder: string): Promise<void> {
    return request<void>("folders.forget", { folder });
  },
  /** Entrées de `path` (le dossier par défaut) ; `glob` (`*.md`, ou un chemin avec `**` et `/`) parcourt les sous-dossiers s’il contient `/`. */
  entries(
    folder: string,
    path = "",
    options: { recursive?: boolean; glob?: string } = {},
  ): Promise<{ entries: FolderEntry[]; truncated: boolean }> {
    return request("folders.entries", { folder, path, ...options });
  },
  /** L’entrée, ou `null` si elle n’existe pas. */
  stat(folder: string, path: string): Promise<FolderEntry | null> {
    return request("folders.stat", { folder, path });
  },
  readText(folder: string, path: string): Promise<string> {
    return request("folders.readText", { folder, path });
  },
  /** Contenu en base64. */
  readFile(folder: string, path: string): Promise<{ data: string }> {
    return request("folders.readFile", { folder, path });
  },
  /** Écriture atomique ; les dossiers parents sont créés. */
  writeText(folder: string, path: string, text: string): Promise<void> {
    return request<void>("folders.writeText", { folder, path, text });
  },
  writeFile(folder: string, path: string, data: string): Promise<void> {
    return request<void>("folders.writeFile", { folder, path, data });
  },
  /** Fichier JSON (une configuration partagée de l’équipe). */
  async readJson<Data = unknown>(folder: string, path: string): Promise<Data> {
    const text = await folders.readText(folder, path);
    try {
      return JSON.parse(text) as Data;
    } catch (error) {
      throw new AlfredSdkError(`« ${path} » n’est pas du JSON valide.`, String(error));
    }
  },
  /** Écrit du JSON indenté de deux espaces, terminé par un retour à la ligne : un diff lisible dans git. */
  writeJson(folder: string, path: string, data: unknown): Promise<void> {
    return folders.writeText(folder, path, `${JSON.stringify(data, null, 2)}\n`);
  },
  mkdir(folder: string, path: string): Promise<void> {
    return request<void>("folders.mkdir", { folder, path });
  },
  /** Vers la corbeille du système. */
  remove(folder: string, path: string): Promise<void> {
    return request<void>("folders.remove", { folder, path });
  },
  /** Renomme ou déplace dans le dossier, sans écraser. */
  rename(folder: string, path: string, to: string): Promise<void> {
    return request<void>("folders.rename", { folder, path, to });
  },
  /** Ouvre dans l’explorateur (défaut), l’éditeur de code ou un terminal du poste (page ou panneau). */
  open(folder: string, path = "", app: "explorer" | "editor" | "terminal" = "explorer"): Promise<{ opened: string }> {
    return request("folders.open", { folder, path, app });
  },
  /**
   * Prévient à chaque lot de changements dans le dossier : chemins relatifs, `.git` (ou `api/.git`) pour l’état
   * d’un dépôt (branche, index). Rend la fonction de désabonnement.
   */
  async watch(folder: string, handler: (paths: string[]) => void): Promise<() => void> {
    const stop = onShellEvent("folderChanged", (payload) => {
      const change = payload as { folder?: string; paths?: string[] } | null;
      if (change?.folder === folder) handler(change.paths ?? []);
    });
    try {
      await request<void>("folders.watch", { folder });
    } catch (error) {
      stop();
      throw error;
    }
    return stop;
  },
};
