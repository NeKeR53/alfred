/** SDK : documents, images et lecture de leur contenu. */

import { request } from "./bridge";
import type { FileInfo } from "./files";

// --- Documents ------------------------------------------------------------------------------------------------

type CellValue = string | number | boolean | null;

/** Bloc d’un PDF ou d’un document Word produit par `documents.pdf` ou `documents.docx`. */
export type DocumentBlock =
  | { type: "heading"; text: string; level?: 1 | 2 | 3 }
  | { type: "paragraph"; text: string }
  | { type: "list"; items: string[]; ordered?: boolean }
  | { type: "table"; columns: string[]; rows: CellValue[][]; widths?: number[] }
  | { type: "pageBreak" };

/**
 * Produit des documents (PDF, CSV, Excel, Word, PowerPoint, rangés comme fichiers du module) et lit le texte de ceux
 * qu’on reçoit.
 */
export const documents = {
  /** PDF A4 : titre facultatif, puis les blocs dans l’ordre ; pages numérotées. */
  pdf(options: { name: string; title?: string; blocks: DocumentBlock[] }): Promise<FileInfo> {
    return request("documents.pdf", options);
  },
  /** CSV en UTF-8, séparé par `;` par défaut (Excel en français l’ouvre tel quel). */
  csv(options: { name: string; columns?: string[]; rows: CellValue[][]; separator?: string }): Promise<FileInfo> {
    return request("documents.csv", options);
  },
  /** Classeur Excel (.xlsx) : une feuille par entrée, en-têtes en gras. */
  xlsx(options: {
    name: string;
    sheets: { name?: string; columns?: string[]; rows: CellValue[][] }[];
  }): Promise<FileInfo> {
    return request("documents.xlsx", options);
  },
  /** Document Word (.docx) A4 : titre facultatif, puis les mêmes blocs que `documents.pdf`. */
  docx(options: { name: string; title?: string; blocks: DocumentBlock[] }): Promise<FileInfo> {
    return request("documents.docx", options);
  },
  /**
   * Présentation PowerPoint (.pptx) 16:9. `title` ajoute une diapositive de titre en tête ; chaque diapositive a un
   * titre, un texte, des puces, un tableau et des notes, chacun facultatif.
   */
  pptx(options: { name: string; title?: string; slides: DocumentSlide[] }): Promise<FileInfo> {
    return request("documents.pptx", options);
  },
  /**
   * Texte d’un fichier du module. PDF, PowerPoint (.pptx) : pages ou diapositives séparées par un saut de page `\f`.
   * Classeur (xlsx, xls, xlsb, ods) : une feuille après l’autre (`# Nom` puis une ligne par rangée, cellules séparées
   * par une tabulation). Word (.docx), texte. Image, et page de PDF scannée : lue par l’OCR local, si l’utilisateur a
   * installé son modèle (sinon une image est refusée, et `unreadPages` liste les pages scannées restées sans texte).
   */
  extractText(id: string): Promise<ExtractedText> {
    return request("documents.extractText", { id });
  },
  /**
   * Lit le texte d’une image (png, jpeg, webp…) ou de toutes les pages d’un PDF avec l’OCR local (PP-OCRv6, français
   * compris). Pour une image, `lines` donne chaque ligne avec sa certitude (0 à 1) et son cadre en pixels
   * `[x0, y0, x1, y1]`. Erreur si le modèle n’est pas installé (Réglages › Modèles › Voir, entendre, chercher).
   */
  ocr(id: string): Promise<{ text: string; pages: number | null; lines: OcrLine[] | null }> {
    return request("documents.ocr", { id });
  },
};

/**
 * Compréhension des images : décrire une photo, un schéma, un graphique ou une capture d’écran, ou répondre à une
 * question dessus. Calculée sur l’ordinateur (modèle Qwen-VL, à télécharger dans Réglages › Modèles › Voir, entendre, chercher) ou par le
 * service d’IA choisi par l’utilisateur. Compter quelques secondes par image sur la carte graphique, bien plus sur le
 * processeur : une série d’images se traite dans une tâche de fond (`jobs`).
 */
export const vision = {
  /**
   * Description en français d’une image du module (fichier par son `id`), terminée par une ligne « Mots-clés : ».
   * Gardée par empreinte de l’image : la même image n’est pas décrite deux fois (`cached`).
   */
  describe(id: string): Promise<VisionReply & { cached: boolean }> {
    return request("vision.describe", { id });
  },
  /** Réponse à une question sur une image du module (« Combien de pièces sur ce plan ? »). */
  ask(id: string, question: string): Promise<VisionReply> {
    return request("vision.ask", { id, question });
  },
  /** Un moteur est-il prêt pour ce module ? `where` : `local` ou `remote`. */
  status(): Promise<{ ready: boolean; where: "local" | "remote" | null; model: string | null }> {
    return request("vision.status", {});
  },
};

/** Réponse de `vision.describe` et `vision.ask`. */
export interface VisionReply {
  text: string;
  /** Le modèle qui a répondu (« Qwen3-VL 4B », ou « modèle (hôte) » pour un service). */
  model: string;
  seconds: number;
}

/** Diapositive d’une présentation produite par `documents.pptx`. */
export interface DocumentSlide {
  title?: string;
  /** Texte libre sous le titre, sans puce (une ligne par paragraphe). */
  text?: string;
  bullets?: string[];
  table?: { columns?: string[]; rows: CellValue[][] };
  /** Notes de l’orateur. */
  notes?: string;
}

/** Texte lu par `documents.extractText`. */
export interface ExtractedText {
  text: string;
  /** Pages d’un PDF ou diapositives d’une présentation ; `null` pour les autres fichiers. */
  pages: number | null;
  truncated: boolean;
  /** Pages (à partir de 1) lues par l’OCR : pages scannées d’un PDF, ou `[1]` pour une image. */
  ocrPages?: number[];
  /** Pages scannées d’un PDF restées sans texte, faute de modèle d’OCR installé. */
  unreadPages?: number[];
  /** Noms des feuilles d’un classeur, dans l’ordre du texte. */
  sheets?: string[];
  /**
   * Image presque sans texte (photo, schéma) : sa description, si la compréhension des images est réglée. Elle est
   * aussi ajoutée à `text` (« Description de l’image : … »), pour que l’image se retrouve par la recherche.
   */
  description?: string;
  /** La description a échoué (service injoignable, réglage illisible) : `text` n’a que l’OCR. */
  descriptionError?: string;
}

/** Ligne lue par `documents.ocr` dans une image. */
export interface OcrLine {
  text: string;
  confidence: number;
  box: [number, number, number, number];
}
