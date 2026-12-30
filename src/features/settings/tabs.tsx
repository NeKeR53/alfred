/**
 * Rubriques des Réglages, dans l’ordre du menu : 15 lignes, plus « Premiers pas » tant qu’il reste une étape, et
 * « Atelier » pour un créateur. Vous (ce qui ne regarde que vous), Alfred, l’espace ouvert, puis l’ordinateur. La page
 * d’un module s’ouvre depuis « Modules ».
 *
 * Ce registre est léger : des noms, des icônes, les réglages à trouver. Le code d’une rubrique se charge à son
 * ouverture (`load`). Un onglet = un crochet : seul celui qui est ouvert tourne.
 */
import {
  Archive,
  Bot,
  Brain,
  Clock,
  Cpu,
  FolderOpen,
  Keyboard,
  KeyRound,
  ListChecks,
  type LucideIcon,
  Mic,
  Package,
  Palette,
  PanelLeft,
  Power,
  ShieldCheck,
  Sparkles,
  Wrench,
} from "lucide-react";
import type { AlfredMessages } from "../../i18n";
import { fr } from "../../i18n/locales/fr";
import { listIcon } from "../../shell/icons";
import type { BuiltInTab, RubricLoader } from "../../shell/types";
import { loadAccessSettings } from "../access/api";
import { loadActivitySettings } from "../activity/api";
import { loadAgentsRubric, loadAnswerTab } from "../agentSettings/api";
import { loadSensesTab } from "../aiModels/api";
import { loadMemorySettings } from "../memory/api";
import { loadAccountsRubric, loadModulesRubric, loadSkillsTab } from "../modules/api";
import { loadNavigationSettings } from "../navigation/api";
import { loadAppearanceSettings, loadSpaceSettings } from "../space/api";
import { loadListensTab, loadMeetingTab, loadSpeaksTab } from "../voice/api";
import { MODULES_RUBRIC, START_RUBRIC } from "./open";
import { settingsEntries } from "./search";

/** Chargeurs des rubriques : écrits une fois, ils identifient une rubrique déjà chargée. */
const load = {
  start: () => import("./StartRubric").then((m) => m.useStartRubric),
  appearance: () => loadAppearanceSettings().then((m) => m.useAppearanceSections),
  menu: () => loadNavigationSettings().then((m) => m.useNavigationSections),
  speaks: () => loadSpeaksTab().then((m) => m.useSpeaksTab),
  listens: () => loadListensTab().then((m) => m.useListensTab),
  meeting: () => loadMeetingTab().then((m) => m.useMeetingTab),
  shortcuts: () => import("../../app/ShortcutSettings").then((m) => m.useShortcutsRubric),
  agents: () => loadAgentsRubric().then((m) => m.useAgentsRubric),
  answer: () => loadAnswerTab().then((m) => m.useAnswerTab),
  senses: () => loadSensesTab().then((m) => m.useSensesSections),
  memory: () => loadMemorySettings().then((m) => m.useMemoryRubric),
  automations: () => loadActivitySettings().then((m) => m.useActivitySections),
  installed: () => loadModulesRubric().then((m) => m.useInstalledView),
  discover: () => loadModulesRubric().then((m) => m.useDiscoverView),
  skillsHere: () => loadSkillsTab().then((m) => m.useSpaceSkillsView),
  skillsComputer: () => loadSkillsTab().then((m) => m.useComputerSkillsView),
  skillsOffered: () => loadSkillsTab().then((m) => m.useOfferedSkillsView),
  accounts: () => loadAccountsRubric().then((m) => m.useAccountsRubric),
  access: () => loadAccessSettings().then((m) => m.useAccessSections),
  backups: () => import("./rubrics/backups").then((m) => m.useBackupsRubric),
  spaces: () => loadSpaceSettings().then((m) => m.useSpacesRubric),
  system: () => import("./rubrics/system").then((m) => m.useSystemRubric),
  workshop: () => import("./rubrics/workshop").then((m) => m.useWorkshopRubric),
} satisfies Record<string, RubricLoader>;

/** Page d’un module, et page qu’un module place dans les Réglages : leur crochet reçoit l’identifiant ouvert. */
export const loadModulePage: RubricLoader = () => import("./rubrics/modulePage").then((m) => m.useModulePage);
export const loadSettingsPage: RubricLoader = () => import("./rubrics/modulePage").then((m) => m.useSettingsPage);

export function buildSettingsTabs(t: AlfredMessages): BuiltInTab[] {
  const { keywords } = t.settings;
  const { labels, groups, tabs } = t.rubrics;
  const entries = settingsEntries(t);
  const rubric = (id: string, label: string, Icon: LucideIcon, group: string, more: Partial<BuiltInTab>) => ({
    id,
    label,
    icon: listIcon(Icon),
    group,
    searchEntries: entries[id],
    ...more,
  });
  return [
    rubric(START_RUBRIC, labels.start, ListChecks, "start", { load: load.start }),
    rubric("apparence", labels.appearance, Palette, "you", {
      groupTitle: groups.you,
      load: load.appearance,
      keywords: keywords.appearance,
    }),
    rubric("menu", labels.menu, PanelLeft, "you", { load: load.menu, keywords: keywords.menu }),
    rubric("voix", labels.voice, Mic, "you", {
      tabs: [
        { id: "parle", label: t.voice.tabs.speaks, load: load.speaks },
        { id: "vous", label: t.voice.tabs.listens, load: load.listens },
        { id: "reunion", label: t.voice.tabs.meeting, load: load.meeting },
      ],
      keywords: keywords.voice,
    }),
    rubric("raccourcis", labels.shortcuts, Keyboard, "you", { load: load.shortcuts, keywords: keywords.shortcuts }),
    rubric("agents", labels.agents, Bot, "alfred", {
      groupTitle: groups.alfred,
      load: load.agents,
      keywords: keywords.agents,
    }),
    rubric("modeles", labels.models, Cpu, "alfred", {
      tabs: [
        { id: "repondre", label: tabs.answer, load: load.answer },
        { id: "autres", label: tabs.senses, load: load.senses },
      ],
      keywords: keywords.aiModels,
    }),
    rubric("memoire", labels.memory, Brain, "alfred", { load: load.memory, keywords: keywords.memory }),
    rubric("autos", labels.automations, Clock, "alfred", { load: load.automations, keywords: keywords.automations }),
    rubric(MODULES_RUBRIC, labels.modules, Package, "space", {
      groupTitle: groups.space,
      tabs: [
        { id: "installes", label: tabs.installed, load: load.installed },
        { id: "decouvrir", label: tabs.discover, load: load.discover },
      ],
      keywords: keywords.modules,
    }),
    rubric("skills", labels.skills, Sparkles, "space", {
      tabs: [
        { id: "espace", label: tabs.skillsHere, load: load.skillsHere },
        { id: "poste", label: tabs.skillsComputer, load: load.skillsComputer },
        { id: "decouvrir", label: tabs.discover, load: load.skillsOffered },
      ],
      keywords: keywords.skills,
    }),
    rubric("comptes", labels.accounts, KeyRound, "space", { load: load.accounts, keywords: keywords.accounts }),
    rubric("acces", labels.access, ShieldCheck, "space", { load: load.access, keywords: keywords.access }),
    rubric("sauvegardes", labels.backups, Archive, "space", { load: load.backups, keywords: keywords.backups }),
    rubric("espaces", labels.spaces, FolderOpen, "computer", {
      groupTitle: groups.computer,
      load: load.spaces,
      keywords: keywords.spaces,
    }),
    rubric("systeme", labels.system, Power, "computer", { load: load.system, keywords: keywords.system }),
    rubric("atelier", labels.workshop, Wrench, "computer", {
      load: load.workshop,
      keywords: keywords.workshop,
      creatorOnly: true,
    }),
  ];
}

/** Rubriques à montrer : « Atelier » à un créateur, « Premiers pas » tant qu’il reste une étape. */
export const shownRubrics = (tabs: BuiltInTab[], { creator, finished }: { creator: boolean; finished: boolean }) =>
  tabs.filter((tab) => (creator || !tab.creatorOnly) && !(finished && tab.id === START_RUBRIC));

/** Rubriques en français, la langue de référence (tests, recherche hors d’un composant). */
export const settingsTabs: BuiltInTab[] = buildSettingsTabs(fr);

export { openSettings } from "./open";
