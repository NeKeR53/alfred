/**
 * Rubriques des Réglages faites d’une partie d’une autre (refonte en îlots, socle-ui 3.11) : une rubrique = un sujet.
 * Chaque crochet reprend les sections de la rubrique d’origine et n’en garde que son sujet ; seul celui de la rubrique
 * ouverte tourne (SettingsModal).
 */
import { Gauge } from "lucide-react";
import type { SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { useShell } from "../../shell/store";
import type { RubricView } from "../../shell/types";
import { useAccessSections } from "../access/AccessSettings";
import { useAgentSections } from "../agentSettings/AgentSettings";
import { useSecretModelsSection } from "../aiModels/secretSettings";
import { usePalette } from "../palette/CommandPalette";
import { useProfileSection } from "../profile/ProfileSettings";
import { useRosterSection } from "../roster/RosterSettings";
import { useAppearanceSections } from "../space/AppearanceSettings";
import { useBackupsRubric as useBackupsOf, useTransferSections as useTransferOf } from "../space/BackupsSection";

const visible = (section: SettingsSection): SettingsSection => ({ ...section, advanced: false });

/** Apparence : langue, mode, thème, densité, accent, taille du texte. Les thèmes personnels ont leur rubrique. */
export function useAppearanceRubric(): SettingsSection[] {
  const t = useT();
  return useAppearanceSections()
    .filter((section) => section.id !== "themes")
    .map((section) =>
      section.id === "appearance" ? { ...section, title: section.title ?? t.appearance.title } : section,
    );
}

/** Thèmes personnels (Avancé) : les fichiers de thème gardés sur cet ordinateur. */
export function useThemesRubric(): SettingsSection[] {
  return useAppearanceSections()
    .filter((section) => section.id === "themes")
    .map(visible);
}

/** Agent : vos agents (Alfred, Builder, les fiches de l’espace), les harnais, le modèle des conversations, l’autonomie. Les skills ont leur rubrique, et se donnent à chaque agent. */
export function useAgentRubric(): SettingsSection[] {
  const roster = useRosterSection();
  return [
    roster,
    ...useAgentSections()
      .filter((section) => section.id !== "archived" && section.id !== "text-editor")
      .map((section) =>
        section.id === "harnesses"
          ? visible(section)
          : section.id === "defaults"
            ? { ...section, settings: section.settings?.filter((row) => row.id === "conversations") }
            : section,
      ),
  ];
}

/** Conversations : le modèle qui titre les conversations, celui des pages, puis les conversations archivées. */
export function useConversationsRubric(): SettingsSection[] {
  return useAgentSections()
    .filter((section) => section.id === "defaults" || section.id === "archived")
    .map((section) =>
      section.id === "defaults"
        ? { ...section, settings: section.settings?.filter((row) => row.id !== "conversations") }
        : section,
    );
}

/** Éditeur de texte (Avancé). */
export function useTextEditorRubric(): SettingsSection[] {
  return useAgentSections()
    .filter((section) => section.id === "text-editor")
    .map(visible);
}

/** Accès et confidentialité : accès accordés, dossiers de l’ordinateur, puis les modèles secrets. */
export function useAccessRubric(): SettingsSection[] {
  const secret = useSecretModelsSection();
  return [...useAccessSections(), visible(secret)];
}

/** Profil créateur (Avancé). */
export function useProfileRubric(): SettingsSection[] {
  return [useProfileSection()];
}

/** Diagnostic (Avancé) : le moniteur de performance, qui s’ouvre aussi par la palette. */
export function useDiagnosticRubric(): SettingsSection[] {
  const d = useT().rubrics.diagnostic;
  return [
    {
      id: "diagnostic",
      settings: [
        {
          id: "monitor",
          type: "item",
          label: d.monitor,
          description: d.monitorDescription,
          icon: <Gauge size={16} aria-hidden="true" />,
          hue: "steel",
          actions: [
            { id: "open", label: d.open, primary: true, onPress: () => usePalette.getState().setMonitor(true) },
          ],
        },
      ],
    },
  ];
}

/** Sauvegardes de l’espace ouvert. */
export function useBackupsRubric(): RubricView {
  return useBackupsOf(useShell((state) => state.snapshot) ?? null);
}

/** Exporter et importer les données d’un module. */
export function useTransferRubric(): SettingsSection[] {
  return useTransferOf(useShell((state) => state.snapshot) ?? null);
}
