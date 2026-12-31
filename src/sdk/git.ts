/** SDK : git des dossiers choisis. */

import { request } from "./bridge";

export interface GitFileStatus {
  path: string;
  from?: string;
  kind: "modified" | "added" | "deleted" | "renamed" | "copied" | "typechange" | "untracked" | "conflicted";
  staged: boolean;
  unstaged: boolean;
}

export interface GitStatus {
  /** Dossier du dépôt, relatif au dossier accordé. */
  repo: string;
  branch: string | null;
  head: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  clean: boolean;
  files: GitFileStatus[];
  operation: "merge" | "rebase" | "cherry-pick" | "revert" | null;
}

export interface GitBranch {
  name: string;
  head: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  current: boolean;
  remote: string | null;
  date: string;
  subject: string;
}

export interface GitTag {
  name: string;
  commit: string;
  annotated: boolean;
  date: string;
  message: string;
}

export interface GitCommit {
  id: string;
  message: string;
  date: string;
  author: string;
  files: string[];
  lines: Array<{ added: number; removed: number } | null>;
}

/** `repo` : le dépôt, relatif au dossier accordé (le dossier lui-même par défaut). */
type InRepo = { repo?: string };

/**
 * Git dans un dossier accordé : sans crochet, avec les identifiants, le proxy et les certificats du poste. Les
 * chemins (`file`, `paths`) sont relatifs au dépôt.
 */
export const git = {
  /** Dépôts du dossier, sur trois niveaux (les composants d’un produit). */
  repositories(folder: string): Promise<Array<{ repo: string; name: string }>> {
    return request("git.repositories", { folder });
  },
  status(folder: string, options: InRepo = {}): Promise<GitStatus> {
    return request("git.status", { folder, ...options });
  },
  branches(
    folder: string,
    options: InRepo = {},
  ): Promise<{ current: string | null; local: GitBranch[]; remote: GitBranch[] }> {
    return request("git.branches", { folder, ...options });
  },
  /** Du plus récent au plus ancien. */
  tags(folder: string, options: InRepo = {}): Promise<GitTag[]> {
    return request("git.tags", { folder, ...options });
  },
  log(
    folder: string,
    options: InRepo & { ref?: string; file?: string; since?: string; limit?: number } = {},
  ): Promise<GitCommit[]> {
    return request("git.log", { folder, ...options });
  },
  /** Écart : commits de `head` (HEAD par défaut) absents de `base` (`ahead`, `commits`) et l’inverse (`behind`). */
  compare(
    folder: string,
    options: InRepo & { base: string; head?: string },
  ): Promise<{ base: string; head: string; ahead: number; behind: number; commits: GitCommit[] }> {
    return request("git.compare", { folder, ...options });
  },
  /** Sans `from` : les changements non indexés (`staged` : ceux indexés). 2 Mo de texte au plus. */
  diff(
    folder: string,
    options: InRepo & { from?: string; to?: string; file?: string; staged?: boolean } = {},
  ): Promise<{
    text: string;
    truncated: boolean;
    files: Array<{ path: string; added: number | null; removed: number | null }>;
  }> {
    return request("git.diff", { folder, ...options });
  },
  /** Contenu d’un fichier à une révision. */
  show(folder: string, ref: string, file: string, options: InRepo = {}): Promise<string> {
    return request("git.show", { folder, ref, file, ...options });
  },
  fetch(folder: string, options: InRepo & { remote?: string } = {}): Promise<GitStatus> {
    return request("git.fetch", { folder, ...options });
  },
  /** Avance rapide seulement ; `rebase: true` rejoue les commits locaux (annulé en cas de conflit). */
  pull(folder: string, options: InRepo & { rebase?: boolean } = {}): Promise<GitStatus> {
    return request("git.pull", { folder, ...options });
  },
  /** Branche courante (ou `branch`) vers son distant, suivie s’il le faut ; ou un `tag`. Jamais de force. */
  push(
    folder: string,
    options: InRepo & { remote?: string; branch?: string; tag?: string } = {},
  ): Promise<{ remote: string; branch?: string; tag?: string }> {
    return request("git.push", { folder, ...options });
  },
  /** `paths` : seulement ces chemins (nouveaux fichiers compris) ; sinon tout. `commit` vaut `null` si rien n’a changé. */
  commit(folder: string, options: InRepo & { message: string; paths?: string[] }): Promise<{ commit: string | null }> {
    return request("git.commit", { folder, ...options });
  },
  /** Change de branche ; `create` la crée (depuis `start`). Une branche distante seule devient locale. */
  switch(
    folder: string,
    branch: string,
    options: InRepo & { create?: boolean; start?: string } = {},
  ): Promise<GitStatus> {
    return request("git.switch", { folder, branch, ...options });
  },
  /** Tag annoté avec `message`, léger sinon ; `git.push(folder, { tag })` pour le partager. */
  createTag(folder: string, options: InRepo & { name: string; ref?: string; message?: string }): Promise<void> {
    return request<void>("git.createTag", { folder, ...options });
  },
  /** Clone `url` (https ou ssh) dans `path`, un sous-dossier neuf du dossier accordé. */
  clone(folder: string, url: string, path: string): Promise<void> {
    return request<void>("git.clone", { folder, url, path });
  },
};
