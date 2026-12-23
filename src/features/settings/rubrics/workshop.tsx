/** Réglages › Atelier, pour un créateur : l’éditeur de texte, le moniteur de performance, l’historique des réglages. */
import { Gauge } from "lucide-react";
import type { SettingsSection } from "socle-ui";
import { useT } from "../../../i18n";
import { listIcon } from "../../../shell/icons";
import { useAgentSections } from "../../agentSettings/AgentSettings";
import { usePalette } from "../../palette/store";
import { useHistoryRubric } from "../../space/SpaceSettings";

/** Le moniteur de performance, qui s’ouvre aussi par la palette. */
function useDiagnosticSection(): SettingsSection {
  const d = useT().rubrics.diagnostic;
  return {
    id: "diagnostic",
    settings: [
      {
        id: "monitor",
        type: "item",
        label: d.monitor,
        description: d.monitorDescription,
        icon: listIcon(Gauge),
        hue: "steel",
        actions: [{ id: "open", label: d.open, primary: true, onPress: () => usePalette.getState().setMonitor(true) }],
      },
    ],
  };
}

export function useWorkshopRubric(): SettingsSection[] {
  const editor = useAgentSections().filter((section) => section.id === "text-editor");
  const diagnostic = useDiagnosticSection();
  const history = useHistoryRubric();
  return [...editor.map((section) => ({ ...section, advanced: false })), diagnostic, ...history];
}
