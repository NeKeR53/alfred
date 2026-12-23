/**
 * Réglages › Atelier, pour un créateur : l’éditeur où ouvrir un dossier, les derniers changements des réglages, et ce
 * qui aide à comprendre une lenteur ou une panne.
 *
 * Chargement : l’éditeur connu s’affiche ; `space.history` remplit les changements en arrière-plan. Une panne de git se
 * dit dans sa section, le reste marche.
 */
import { Gauge } from "lucide-react";
import { useT } from "../../../i18n";
import { listIcon } from "../../../shell/icons";
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { useTextEditorSection } from "../../agentSettings/textEditor";
import { usePalette } from "../../palette/store";
import { useHistorySection } from "../../space/SpaceSettings";

/** Ce qu’il faut pour comprendre une panne : des versions seulement, ni nom, ni chemin, ni clé. */
export function diagnosticText(): string {
  const { info, snapshot } = useShell.getState();
  return JSON.stringify(
    {
      alfred: info?.version,
      platform: info?.platform,
      webview: navigator.userAgent,
      language: navigator.language,
      screen: `${window.innerWidth}×${window.innerHeight} @${window.devicePixelRatio}`,
      modules: snapshot?.modules.map(({ id, version }) => ({ id, version })),
    },
    null,
    2,
  );
}

export function useWorkshopRubric(): RubricView {
  const d = useT().rubrics.diagnostic;
  const editor = useTextEditorSection();
  const history = useHistorySection();
  return {
    actions: [
      { id: "copy", kind: "copy", label: d.copy, copyValue: diagnosticText },
      {
        id: "monitor",
        label: d.monitor,
        icon: listIcon(Gauge),
        onPress: () => usePalette.getState().setMonitor(true),
      },
    ],
    sections: [editor, history],
  };
}
