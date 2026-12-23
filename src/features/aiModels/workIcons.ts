/** L’icône de chaque travail de l’IA, la même dans Réglages › Modèles et sur la page d’un module. */
import {
  AudioLines,
  Captions,
  ListChecks,
  type LucideIcon,
  PenLine,
  ScanEye,
  ScanText,
  Sparkles,
  TextSearch,
  Users,
} from "lucide-react";
import type { ReactNode } from "react";
import { listIcon } from "../../shell/icons";

const ICONS: Partial<Record<string, LucideIcon>> = {
  transcription: Captions,
  speech: AudioLines,
  diarization: Users,
  embeddings: TextSearch,
  ocr: ScanText,
  vision: ScanEye,
  decisions: ListChecks,
  llm: PenLine,
};

export const workIcon = (capability: string): ReactNode => listIcon(ICONS[capability] ?? Sparkles);
