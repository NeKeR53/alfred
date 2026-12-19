import {
  Activity,
  Archive,
  ArrowLeftRight,
  Bot,
  Brain,
  CloudDownload,
  Cpu,
  FolderOpen,
  Gauge,
  History,
  Keyboard,
  KeyRound,
  ListTodo,
  MessagesSquare,
  Mic,
  Package,
  Paintbrush,
  Palette,
  PanelLeft,
  Power,
  ShieldCheck,
  Sparkles,
  SquarePen,
  Store,
  UserCog,
} from "lucide-react";
import { type AlfredMessages, useT } from "../../i18n";
import { fr } from "../../i18n/locales/fr";
import { listIcon } from "../../shell/icons";
import { useShortcutSections } from "../../shell/ShortcutSettings";
import type { BuiltInTab } from "../../shell/types";
import { useActivitySections } from "../activity/ActivitySettings";
import { useAiModelsRubric } from "../aiModels/AiModelsSettings";
import { useBackgroundSections } from "../background/BackgroundSettings";
import { useMemorySections } from "../memory/MemorySettings";
import { useCatalogSections } from "../modules/page/CatalogTab";
import { useModulesRubric } from "../modules/page/ModulesRubric";
import { PluginsRubric } from "../modules/page/PluginsSettings";
import { useNavigationSections } from "../navigation/NavigationSettings";
import { useModelSourceSections } from "../space/ModelSourceSection";
import { useHistoryRubric, useSpacesRubric } from "../space/SpaceSettings";
import { useVoiceSections } from "../voice/VoiceSettings";
import {
  useAccessRubric,
  useAgentRubric,
  useAppearanceRubric,
  useBackupsRubric,
  useConversationsRubric,
  useDiagnosticRubric,
  useProfileRubric,
  useTextEditorRubric,
  useThemesRubric,
  useTransferRubric,
} from "./rubrics";
import { useStartRubric } from "./StartRubric";

/** Icône du menu : un composant monté au lieu de deux (`listIcon`), sur une liste de 25 rubriques. */
const icon = (Icon: typeof Bot) => listIcon(Icon);

/** « Menu de gauche » : l’ordre et l’apparence des sections, des onglets et des pages des Réglages. */
function useMenuSections() {
  const t = useT();
  return useNavigationSections().map((section, index) =>
    index === 0 ? { ...section, title: section.title ?? t.rubrics.labels.menu } : section,
  );
}

/**
 * Rubriques des Réglages, dans l’ordre de la barre latérale (refonte en îlots, socle-ui 3.11) : une rubrique = un
 * sujet, avec sa tuile teintée, sa phrase d’intro et son état. « Bien démarrer » d’abord (le parcours, puis ce qui
 * attend un geste). Puis Vous (ce qui ne regarde que vous), Cet espace de travail, Assistant, Extensions, et Avancé
 * (le détail technique). Puis le groupe Modules : une page par module installé (SettingsModal). Rien de la création
 * des modules : c’est la page Création. Les pages de l’espace de travail placées dans les Réglages suivent. Libellés
 * et mots-clés dans la langue de l’interface.
 */
export function buildSettingsTabs(t: AlfredMessages): BuiltInTab[] {
  const { keywords } = t.settings;
  const { labels, groups, intros } = t.rubrics;
  return [
    {
      id: "start",
      label: labels.start,
      group: "start",
      icon: icon(ListTodo),
      hue: "blue",
      intro: intros.start,
      useRubric: useStartRubric,
    },
    {
      id: "appearance",
      label: labels.appearance,
      group: "you",
      groupTitle: groups.you,
      icon: icon(Palette),
      hue: "violet",
      intro: intros.appearance,
      useSections: useAppearanceRubric,
      keywords: keywords.appearance,
    },
    {
      id: "menu",
      label: labels.menu,
      group: "you",
      icon: icon(PanelLeft),
      hue: "steel",
      intro: intros.menu,
      useSections: useMenuSections,
      keywords: keywords.appearance,
    },
    {
      id: "shortcuts",
      label: labels.shortcuts,
      group: "you",
      icon: icon(Keyboard),
      hue: "steel",
      intro: intros.shortcuts,
      useSections: useShortcutSections,
      keywords: keywords.shortcuts,
    },
    {
      id: "voice",
      label: labels.voice,
      group: "you",
      icon: icon(Mic),
      hue: "pink",
      intro: intros.voice,
      useSections: useVoiceSections,
    },
    // Alfred sans sa fenêtre (AP-1) : fermer la cache, et l’ouvrir à l’ouverture de session.
    {
      id: "background",
      label: labels.background,
      group: "you",
      icon: icon(Power),
      hue: "steel",
      intro: intros.background,
      useSections: useBackgroundSections,
    },
    {
      id: "spaces",
      label: labels.spaces,
      group: "space",
      groupTitle: groups.space,
      icon: icon(FolderOpen),
      hue: "blue",
      intro: intros.spaces,
      useRubric: useSpacesRubric,
    },
    {
      id: "backups",
      label: labels.backups,
      group: "space",
      icon: icon(Archive),
      hue: "teal",
      intro: intros.backups,
      useRubric: useBackupsRubric,
    },
    {
      id: "transfer",
      label: labels.transfer,
      group: "space",
      icon: icon(ArrowLeftRight),
      hue: "orange",
      intro: intros.transfer,
      useSections: useTransferRubric,
    },
    // L’activité de l’espace : ce qui tourne seul et ce qui demande un regard.
    {
      id: "activity",
      label: labels.activity,
      group: "space",
      icon: icon(Activity),
      hue: "green",
      intro: intros.activity,
      useSections: useActivitySections,
    },
    {
      id: "agents",
      label: labels.agents,
      group: "assistant",
      groupTitle: groups.assistant,
      icon: icon(Bot),
      hue: "violet",
      intro: intros.agents,
      useSections: useAgentRubric,
    },
    {
      id: "conversations",
      label: labels.conversations,
      group: "assistant",
      icon: icon(MessagesSquare),
      hue: "blue",
      intro: intros.conversations,
      useSections: useConversationsRubric,
    },
    {
      id: "ai-models",
      label: labels.aiModels,
      group: "assistant",
      icon: icon(Cpu),
      hue: "teal",
      intro: intros.aiModels,
      useRubric: useAiModelsRubric,
      keywords: keywords.aiModels,
    },
    {
      id: "memory",
      label: labels.memory,
      group: "assistant",
      icon: icon(Brain),
      hue: "pink",
      intro: intros.memory,
      useSections: useMemorySections,
      keywords: keywords.memory,
    },
    {
      id: "access",
      label: labels.access,
      group: "assistant",
      icon: icon(ShieldCheck),
      hue: "red",
      intro: intros.access,
      useSections: useAccessRubric,
      keywords: keywords.access,
    },
    // Extensions, pour tout profil : ce qui sert à utiliser Alfred. Les modules installés et ceux que proposent les
    // marketplaces, les marketplaces, les skills, puis les comptes et clés dont les modules se servent. La création
    // des modules est sur la page Création ; le groupe « Modules » garde la page de chaque module installé.
    {
      id: "plugins:modules",
      label: labels.modules,
      group: "extensions",
      groupTitle: groups.extensions,
      icon: icon(Package),
      hue: "green",
      intro: intros.modules,
      useRubric: useModulesRubric,
      keywords: keywords.plugins,
    },
    {
      id: "plugins:catalog",
      label: labels.marketplaces,
      group: "extensions",
      icon: icon(Store),
      hue: "orange",
      intro: intros.marketplaces,
      useSections: useCatalogSections,
      keywords: keywords.plugins,
    },
    {
      id: "plugins:skills",
      label: labels.skills,
      group: "extensions",
      icon: icon(Sparkles),
      content: () => <PluginsRubric tab="skills" />,
      keywords: keywords.plugins,
    },
    {
      id: "plugins:accounts",
      label: labels.accounts,
      group: "extensions",
      icon: icon(KeyRound),
      content: () => <PluginsRubric tab="accounts" />,
      keywords: keywords.plugins,
    },
    // Avancé : le détail technique, rangé à part.
    {
      id: "history",
      label: labels.history,
      group: "advanced",
      groupTitle: groups.advanced,
      icon: icon(History),
      hue: "steel",
      intro: intros.history,
      useSections: useHistoryRubric,
    },
    {
      id: "model-source",
      label: labels.modelSource,
      group: "advanced",
      icon: icon(CloudDownload),
      hue: "steel",
      intro: intros.modelSource,
      useSections: useModelSourceSections,
    },
    {
      id: "text-editor",
      label: labels.textEditor,
      group: "advanced",
      icon: icon(SquarePen),
      hue: "steel",
      intro: intros.textEditor,
      useSections: useTextEditorRubric,
    },
    {
      id: "themes",
      label: labels.themes,
      group: "advanced",
      icon: icon(Paintbrush),
      hue: "steel",
      intro: intros.themes,
      useSections: useThemesRubric,
    },
    {
      id: "profile",
      label: labels.profile,
      group: "advanced",
      icon: icon(UserCog),
      hue: "steel",
      intro: intros.profile,
      useSections: useProfileRubric,
    },
    {
      id: "diagnostic",
      label: labels.diagnostic,
      group: "advanced",
      icon: icon(Gauge),
      hue: "steel",
      intro: intros.diagnostic,
      useSections: useDiagnosticRubric,
    },
  ];
}

/** Rubriques en français, la langue de référence (tests, recherche hors d’un composant). */
export const settingsTabs: BuiltInTab[] = buildSettingsTabs(fr);

export { openSettings } from "./open";
