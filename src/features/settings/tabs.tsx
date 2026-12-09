import { Bot, Brain, Cpu, FolderOpen, Keyboard, Mic, Palette, ShieldCheck } from "lucide-react";
import { useShortcutSections } from "../../shell/ShortcutSettings";
import type { BuiltInTab } from "../../shell/types";
import { useAccessSections } from "../access/AccessSettings";
import { useAgentSections } from "../agentSettings/AgentSettings";
import { useAiModelsSections } from "../aiModels/AiModelsSettings";
import { useMemorySections } from "../memory/MemorySettings";
import { useNavigationSections } from "../navigation/NavigationSettings";
import { useAppearanceSections, useSpaceSections } from "../space/SpaceSettings";
import { useVoiceSections } from "../voice/VoiceSettings";

const icon = (Icon: typeof Bot) => <Icon size={16} aria-hidden="true" />;

/** « Apparence et menu » : l’apparence de l’espace de travail, puis l’ordre du menu. */
function useAppearanceAndMenuSections() {
  const appearance = useAppearanceSections().map((section) => ({ ...section, title: section.title ?? "Apparence" }));
  return [...appearance, ...useNavigationSections()];
}

/**
 * Rubriques des Réglages, dans l’ordre de la barre latérale : des préférences seules (refonte des Réglages, 2.1).
 * Général (les espaces de travail, les sauvegardes, l’historique ; les Réglages s’ouvrent dessus), Apparence et menu,
 * Agent, Modèles d’IA (tous les modèles, par défaut, par fonctionnalité et par module), Mémoire, Voix, Raccourcis, puis Accès (accès accordés et dossiers du poste). Modules et Activité ont leur page dans la barre
 * latérale. Les pages de l’espace de travail placées dans les Réglages suivent.
 */
export const settingsTabs: BuiltInTab[] = [
  {
    id: "space",
    label: "Général",
    group: "espace",
    icon: icon(FolderOpen),
    useSections: useSpaceSections,
  },
  {
    id: "appearance",
    label: "Apparence et menu",
    group: "espace",
    icon: icon(Palette),
    useSections: useAppearanceAndMenuSections,
    keywords: ["thème", "mode sombre", "densité", "accent", "ordre du menu", "sections", "onglets", "masquer"],
  },
  {
    id: "agents",
    label: "Agent",
    group: "alfred",
    icon: icon(Bot),
    useSections: useAgentSections,
  },
  {
    id: "ai-models",
    label: "Modèles d’IA",
    group: "alfred",
    icon: icon(Cpu),
    useSections: useAiModelsSections,
    keywords: [
      "modèle",
      "IA",
      "API",
      "clé",
      "fournisseur",
      "embedding",
      "OCR",
      "vision",
      "transcription",
      "dictée",
      "voix",
      "local",
      "télécharger",
      "Hugging Face",
      "source des modèles",
    ],
  },
  {
    id: "memory",
    label: "Mémoire",
    group: "alfred",
    icon: icon(Brain),
    useSections: useMemorySections,
    keywords: ["mémoire", "journal", "souvenir", "consolidation", "synthèse", "oublier", "pause"],
  },
  { id: "voice", label: "Voix", group: "alfred", icon: icon(Mic), useSections: useVoiceSections },
  {
    id: "shortcuts",
    label: "Raccourcis",
    group: "alfred",
    icon: icon(Keyboard),
    useSections: useShortcutSections,
    keywords: ["raccourci", "clavier", "touche", "dictée", "palette"],
  },
  {
    id: "access",
    label: "Accès",
    group: "alfred",
    icon: icon(ShieldCheck),
    useSections: useAccessSections,
    keywords: ["accès accordés", "autorisation", "permission", "dossiers du poste", "dossier"],
  },
];

export { openMarketplaces, openModuleSettings, openSettings } from "./open";
