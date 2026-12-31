/** SDK : fichiers et fichiers déposés. */

import { useEffect, useRef, useState } from "react";
import { onShellEvent, request } from "./bridge";

// --- Fichiers du module ---------------------------------------------------------------------------------------

/** Fichier rangé par Alfred pour le module (pièce jointe, PDF, image, document généré). */
export interface FileInfo {
  id: string;
  name: string;
  mime: string;
  /** Taille en octets. */
  size: number;
  sha256: string;
  createdAt: string;
}

/**
 * Fichiers du module, rangés par Alfred hors de l’espace versionné et copiés avec les sauvegardes. Chaque module
 * ne voit que les siens ; 50 Mo par fichier.
 */
export const files = {
  /** Range un contenu : `data` en base64 (une adresse `data:` est acceptée) ou `text`. */
  save(options: { name: string; data?: string; text?: string; mime?: string }): Promise<FileInfo> {
    return request("files.save", options);
  },
  /** Fichiers du module, du plus récent au plus ancien ; `prefix` filtre sur le nom. */
  list(options: { prefix?: string; limit?: number } = {}): Promise<FileInfo[]> {
    return request("files.list", options);
  },
  get(id: string): Promise<FileInfo> {
    return request("files.get", { id });
  },
  /** Contenu en base64. */
  read(id: string): Promise<{ info: FileInfo; data: string }> {
    return request("files.read", { id });
  },
  /** Contenu lu comme du texte UTF-8. */
  readText(id: string): Promise<string> {
    return request("files.readText", { id });
  },
  remove(id: string): Promise<void> {
    return request<void>("files.remove", { id });
  },
  /** Ouvre le fichier avec l’application du système (page ou panneau seulement). */
  open(id: string): Promise<void> {
    return request<void>("files.open", { id });
  },
  /** Fait choisir des fichiers à l’utilisateur sur son disque et les copie dans le module ; `[]` s’il annule. */
  pick(options: { accept?: string[]; multiple?: boolean } = {}): Promise<FileInfo[]> {
    return request("files.pick", options);
  },
  /** « Enregistrer sous… » : l’utilisateur choisit où copier le fichier ; `false` s’il annule. */
  export(id: string): Promise<boolean> {
    return request("files.export", { id });
  },
  /** Adresse `data:` d’une image du module (5 Mo au plus), pour `<Image src>`. */
  dataUrl(id: string): Promise<string> {
    return request("files.dataUrl", { id });
  },
};

// --- Fichiers déposés sur la page ----------------------------------------------------------------------------

export interface FileDropOptions {
  /**
   * Extensions acceptées, sans point (`["pdf"]`). Absent : tous les types. Un autre fichier n’est pas copié : Alfred
   * dit à l’utilisateur pourquoi.
   */
  accept?: string[];
  /** Fichiers déposés, déjà copiés dans les fichiers du module (mêmes contrôles que `files.save` : 50 Mo au plus). */
  onFiles: (files: FileInfo[]) => void;
  /** Faux : la page ne prend plus de dépôt (le dépôt revient à la conversation de l’agent ouverte à côté). */
  enabled?: boolean;
}

export interface FileDrop {
  /** Des fichiers survolent la page : à passer à `isDraggingFiles` du gabarit (`ListPage`, `Page`, `ChatPage`). */
  isDraggingFiles: boolean;
  /** Les fichiers déposés sont en cours de copie : par exemple `isLoading` de `ListPage`. */
  isImporting: boolean;
}

interface DeclaredDrop {
  accept: string[] | undefined;
  onFiles: (files: FileInfo[]) => void;
  show: (state: FileDrop) => void;
}

const IDLE_DROP: FileDrop = { isDraggingFiles: false, isImporting: false };
/** Dépôts déclarés par le cadre : le plus récent (une sous-vue par-dessus sa page) reçoit les fichiers. */
const declaredDrops: DeclaredDrop[] = [];
let listeningDrops = false;

function announceDrop() {
  const top = declaredDrops.at(-1);
  const sent = top ? request("files.acceptDrops", { accept: top.accept ?? null }) : request("files.refuseDrops");
  void sent.catch((error: unknown) => console.warn("Dépôt de fichiers refusé :", error));
}

function listenDrops() {
  if (listeningDrops) return;
  listeningDrops = true;
  onShellEvent("fileDrag", (payload) => {
    const state = payload as { dragging?: unknown; importing?: unknown } | null;
    declaredDrops.at(-1)?.show({ isDraggingFiles: state?.dragging === true, isImporting: state?.importing === true });
  });
  onShellEvent("filesDropped", (payload) => {
    const dropped = (payload as { files?: unknown } | null)?.files;
    if (Array.isArray(dropped) && dropped.length) declaredDrops.at(-1)?.onFiles(dropped as FileInfo[]);
  });
}

/**
 * Reçoit les fichiers glissés depuis le Finder (ou l’Explorateur) n’importe où sur la page. Alfred montre le survol
 * (`isDraggingFiles`, à passer au gabarit), copie les fichiers dans ceux du module, puis appelle `onFiles` avec leurs
 * `FileInfo`. Le dépôt est un geste de souris : la page garde son action « Ajouter… » (`files.pick`) pour le clavier.
 * Page ou panneau ; une seule déclaration active par cadre, la plus récente.
 */
export function useFileDrop({ accept, onFiles, enabled = true }: FileDropOptions): FileDrop {
  const [state, setState] = useState<FileDrop>(IDLE_DROP);
  const latest = useRef(onFiles);
  latest.current = onFiles;
  const acceptKey = accept ? JSON.stringify(accept) : null;
  useEffect(() => {
    if (!enabled) return;
    listenDrops();
    const entry: DeclaredDrop = {
      accept: acceptKey === null ? undefined : (JSON.parse(acceptKey) as string[]),
      onFiles: (files) => latest.current(files),
      show: setState,
    };
    declaredDrops.at(-1)?.show(IDLE_DROP);
    declaredDrops.push(entry);
    announceDrop();
    return () => {
      const index = declaredDrops.indexOf(entry);
      if (index >= 0) declaredDrops.splice(index, 1);
      setState(IDLE_DROP);
      if (index === declaredDrops.length) announceDrop();
    };
  }, [enabled, acceptKey]);
  return state;
}
