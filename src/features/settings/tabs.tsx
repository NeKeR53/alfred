import {
  Activity,
  Bot,
  Brain,
  Cpu,
  FolderOpen,
  Keyboard,
  KeyRound,
  ListTodo,
  Mic,
  Package,
  Palette,
  ShieldCheck,
  Sparkles,
  Store,
} from "lucide-react";
import { type AlfredMessages, useT } from "../../i18n";
import { fr } from "../../i18n/locales/fr";
import { useShortcutSections } from "../../shell/ShortcutSettings";
import type { BuiltInTab } from "../../shell/types";
import { useAccessSections } from "../access/AccessSettings";
import { useActivitySections } from "../activity/ActivitySettings";
import { useAgentSections } from "../agentSettings/AgentSettings";
import { useAiModelsSections } from "../aiModels/AiModelsSettings";
import { useMemorySections } from "../memory/MemorySettings";
import { useCatalogSections } from "../modules/page/CatalogTab";
import { PluginsRubric } from "../modules/page/PluginsSettings";
import { useNavigationSections } from "../navigation/NavigationSettings";
import { useAppearanceSections, useSpaceSections } from "../space/SpaceSettings";
import { useVoiceSections } from "../voice/VoiceSettings";
import { useTodoSections } from "./TodoSettings";

const icon = (Icon: typeof Bot) => <Icon size={16} aria-hidden="true" />;

/** « Apparence et menu » : l’apparence (langue, thème, taille du texte…), les thèmes, puis l’ordre du menu. */
function useAppearanceAndMenuSections() {
  const t = useT();
  const appearance = useAppearanceSections().map((section) =>
    section.id === "appearance" ? { ...section, title: section.title ?? t.appearance.title } : section,
  );
  return [...appearance, ...useNavigationSections()];
}

/**
 * Rubriques des Réglages, dans l’ordre de la barre latérale : des préférences seules (refonte des Réglages, 2.1).
 * « À faire » d’abord (ce qui manque, chaque ligne avec son bouton ; les Réglages s’ouvrent dessus), puis Général
 * (les espaces de travail, les sauvegardes, l’historique), Apparence et menu, Agent, Modèles d’IA (tous les modèles,
 * par défaut, par fonctionnalité et par module), Mémoire, Voix, Raccourcis, puis Accès (accès accordés et dossiers de
 * l’ordinateur). Puis Extensions : Modules, Skills, Comptes et clés (rubriques pleines, chaque élément dans sa fenêtre) et
 * Marketplaces (deux sections : modules, puis skills). Puis le groupe Modules : une page par module installé (SettingsModal). Rien de la création des modules :
 * c’est la page Création. Les pages de l’espace de travail placées dans les Réglages suivent. Libellés et mots-clés dans la langue de l’interface.
 */
export function buildSettingsTabs(t: AlfredMessages): BuiltInTab[] {
  const { tabs, keywords } = t.settings;
  return [
    { id: "todo", label: tabs.todo, group: "espace", icon: icon(ListTodo), useSections: useTodoSections },
    { id: "space", label: tabs.space, group: "espace", icon: icon(FolderOpen), useSections: useSpaceSections },
    {
      id: "appearance",
      label: tabs.appearance,
      group: "espace",
      icon: icon(Palette),
      useSections: useAppearanceAndMenuSections,
      keywords: keywords.appearance,
    },
    // L’activité de l’espace : ce qui tourne seul et ce qui demande un regard.
    { id: "activity", label: tabs.activity, group: "espace", icon: icon(Activity), useSections: useActivitySections },
    { id: "agents", label: tabs.agents, group: "alfred", icon: icon(Bot), useSections: useAgentSections },
    {
      id: "ai-models",
      label: tabs.aiModels,
      group: "alfred",
      icon: icon(Cpu),
      useSections: useAiModelsSections,
      keywords: keywords.aiModels,
    },
    {
      id: "memory",
      label: tabs.memory,
      group: "alfred",
      icon: icon(Brain),
      useSections: useMemorySections,
      keywords: keywords.memory,
    },
    { id: "voice", label: tabs.voice, group: "alfred", icon: icon(Mic), useSections: useVoiceSections },
    {
      id: "shortcuts",
      label: tabs.shortcuts,
      group: "alfred",
      icon: icon(Keyboard),
      useSections: useShortcutSections,
      keywords: keywords.shortcuts,
    },
    {
      id: "access",
      label: tabs.access,
      group: "alfred",
      icon: icon(ShieldCheck),
      useSections: useAccessSections,
      keywords: keywords.access,
    },
    // Extensions, pour tout profil : ce qui sert à utiliser Alfred. Les modules installés et ceux que proposent les
    // marketplaces, les marketplaces, les skills, puis les comptes et clés dont les modules se servent. La création
    // des modules est sur la page Création ; le groupe « Modules » garde la page de chaque module installé.
    {
      id: "plugins:modules",
      label: tabs.modules,
      group: "extensions",
      groupTitle: t.settings.extensionsGroup,
      icon: icon(Package),
      content: () => <PluginsRubric tab="modules" />,
      keywords: keywords.plugins,
    },
    {
      id: "plugins:catalog",
      label: tabs.marketplaces,
      group: "extensions",
      icon: icon(Store),
      useSections: useCatalogSections,
      keywords: keywords.plugins,
    },
    {
      id: "plugins:skills",
      label: tabs.skills,
      group: "extensions",
      icon: icon(Sparkles),
      content: () => <PluginsRubric tab="skills" />,
      keywords: keywords.plugins,
    },
    {
      id: "plugins:accounts",
      label: tabs.accounts,
      group: "extensions",
      icon: icon(KeyRound),
      content: () => <PluginsRubric tab="accounts" />,
      keywords: keywords.plugins,
    },
  ];
}

/** Rubriques en français, la langue de référence (tests, recherche hors d’un composant). */
export const settingsTabs: BuiltInTab[] = buildSettingsTabs(fr);

export { openSettings } from "./open";
