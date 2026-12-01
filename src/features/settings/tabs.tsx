import {
  Activity,
  Bot,
  Boxes,
  FolderOpen,
  KeyRound,
  Mic,
  Palette,
  ScrollText,
  ShieldCheck,
  SquareCode,
  Store,
  Workflow,
} from "lucide-react";
import type { BuiltInTab } from "../../shell/types";
import { useAccessSections } from "../access/AccessSettings";
import { useAgentSections } from "../agentSettings/AgentSettings";
import { useAutomationsSections } from "../automations/AutomationsSettings";
import { useJournalSections } from "../journal/JournalSettings";
import { useMarketplaceSections } from "../modules/MarketplaceSettings";
import { useModulesSections } from "../modules/ModulesSettings";
import { useNavigationSections } from "../navigation/NavigationSettings";
import { useScriptsSections } from "../scripts/ScriptsSettings";
import { useAppearanceSections, useSpaceSections } from "../space/SpaceSettings";
import { useStatesSections } from "../states/StatesSettings";
import { useVaultSections } from "../vault/VaultSettings";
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
 * Agent, Voix, puis Accès (accès accordés et dossiers du poste). Modules et Activité ont leur page dans la barre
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
    id: "modules",
    label: "Modules",
    group: "espace",
    icon: icon(Boxes),
    useSections: useModulesSections,
  },
  {
    id: "marketplace",
    label: "Marketplace",
    group: "espace",
    icon: icon(Store),
    useSections: useMarketplaceSections,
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
    id: "automations",
    label: "Automatisations",
    group: "espace",
    icon: icon(Workflow),
    useSections: useAutomationsSections,
    keywords: ["cron", "planning", "webhook", "déclencheur", "script"],
  },
  {
    id: "scripts",
    label: "Scripts de l’agent",
    group: "espace",
    icon: icon(SquareCode),
    useSections: useScriptsSections,
    keywords: ["code mode", "alfred run", "exécution", "script gardé", "fonction"],
  },
  { id: "states", label: "États", group: "espace", icon: icon(Activity), useSections: useStatesSections },
  { id: "journal", label: "Journal", group: "espace", icon: icon(ScrollText), useSections: useJournalSections },
  {
    id: "agents",
    label: "Agent",
    group: "alfred",
    icon: icon(Bot),
    useSections: useAgentSections,
  },
  { id: "voice", label: "Voix", group: "alfred", icon: icon(Mic), useSections: useVoiceSections },
  {
    id: "access",
    label: "Accès",
    group: "alfred",
    icon: icon(ShieldCheck),
    useSections: useAccessSections,
    keywords: ["accès accordés", "autorisation", "permission", "dossiers du poste", "dossier"],
  },
  {
    id: "vault",
    label: "Mots de passe et clés",
    group: "alfred",
    icon: icon(KeyRound),
    useSections: useVaultSections,
  },
];

export { openModuleSettings, openSettings } from "./open";
