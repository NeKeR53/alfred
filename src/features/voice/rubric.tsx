/**
 * Ce que les trois onglets de Réglages › Voix partagent : les réglages de la voix, son état, et l’interrupteur de toute
 * la rubrique. Chemin de chargement : les dernières valeurs connues d’abord, puis `voice.settings.get` et
 * `voice.status`, lus sur ce poste. Une relecture en échec garde les valeurs et se dit en tête.
 */
import { useEffect, useState } from "react";
import { Alert, type SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { getVoiceSettings, onAlfredVoice, saveVoiceSettings, type VoiceConfig } from "./api";
import { useVoice } from "./store";

export function useVoiceRubric() {
  const [config, setConfig] = useLastKnown<VoiceConfig | undefined>("reglages/voix", undefined);
  // L’état de la voix n’a qu’une source : `status` du store, que ses actions tiennent à jour (refonte, 2.6).
  const status = useVoice((state) => state.status);
  const statusError = useVoice((state) => state.statusError);
  const [loadError, setLoadError] = useState<string>();
  const t = useT();
  const v = t.voice;

  const load = async () => {
    void useVoice.getState().refresh();
    try {
      setConfig(await getVoiceSettings());
      setLoadError(undefined);
    } catch (error) {
      setLoadError(errorMessage(error));
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture ; le cœur annonce la suite.
  useEffect(() => {
    void load();
    // La fin du téléchargement de la voix d’Alfred, ou un modèle changé dans « Modèles ».
    return onAlfredVoice(() => void useVoice.getState().refresh());
  }, []);

  /** L’effet se voit tout de suite. Un échec rejette, la valeur d’avant remise : la ligne le signale (D-204). */
  const save = async (patch: Partial<VoiceConfig>) => {
    if (!config) return;
    // Les réglages d’état viennent de `status` : on n’écrit jamais une copie périmée de `config` par-dessus.
    const live = useVoice.getState().status;
    const next: VoiceConfig = {
      ...config,
      ...(live
        ? {
            enabled: live.enabled ?? config.enabled,
            dictation: live.dictation ?? config.dictation,
            readNotifications: live.readNotifications ?? config.readNotifications,
            pauseSendMs: live.pauseSendMs ?? config.pauseSendMs,
            readPillTyped: live.readPillTyped ?? config.readPillTyped,
            readReplies: live.readReplies ?? config.readReplies,
          }
        : {}),
      ...patch,
    };
    setConfig(next);
    try {
      useVoice.setState({ status: await saveVoiceSettings(next) });
    } catch (error) {
      setConfig(config);
      throw error;
    }
  };

  /** Pour ce qui n’est pas une ligne de réglage : l’échec est signalé ici. */
  const saveOrReport = (patch: Partial<VoiceConfig>) =>
    save(patch).catch((error) =>
      notify({ title: v.notSaved, description: errorMessage(error), tone: "error", dedupeKey: "voix:reglage" }),
    );

  const enabled = status?.enabled ?? config?.enabled;
  // Rien n’a pu être lu : la panne prend la place des réglages. Déjà lus : elle se dit au-dessus d’eux.
  const failure = !config && loadError ? { title: v.unavailable, text: loadError } : undefined;
  const stale = statusError && !failure ? { title: v.statusNotRead, text: statusError } : undefined;
  const problem = failure ?? stale;

  /** La vue d’un onglet ; `needs` : ses réglages viennent de la configuration de la voix. */
  const view = (sections: SettingsSection[], needs = true): RubricView => ({
    mainSwitch: {
      label: v.name,
      value: enabled ?? true,
      onChange: (on) => useVoice.getState().setEnabled(on),
      onText: v.on,
      offText: v.off,
      isDisabled: enabled === undefined,
    },
    sections: [
      ...(problem
        ? [
            {
              id: "voice-problem",
              content: (
                <Alert
                  announce
                  tone="danger"
                  title={problem.title}
                  action={{ label: t.common.retry, onPress: () => void load() }}
                >
                  {problem.text}
                </Alert>
              ),
            },
          ]
        : []),
      ...(failure && needs ? [] : sections),
    ],
  });

  return { config, status, enabled: enabled ?? false, save, saveOrReport, view };
}
