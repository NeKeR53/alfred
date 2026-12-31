/** Réglages de la conversation vocale continue (AP-12) : fin d’une phrase, arrêt sans parole, interruption par la voix. */
import { useEffect, useState } from "react";
import { errorMessage } from "../../lib/errors";
import { useLastKnown } from "../../shell/lastKnown";
import { type LiveSettings, readLiveSettings, saveLiveSettings } from "./core";

/** Ce que le cœur garde tant que rien n’est réglé. */
export const LIVE_DEFAULTS: LiveSettings = { endSilenceMs: 700, idleSeconds: 0, bargeIn: true };

/** Lus à l’ouverture de la vue ; la dernière valeur connue reste affichée pendant la relecture. */
export function useLiveSettings() {
  const [settings, setSettings] = useLastKnown<LiveSettings | undefined>("pastille-conversation", undefined);
  const [error, setError] = useState<string>();

  const load = async () => {
    try {
      setSettings(await readLiveSettings());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture de la vue ; « Réessayer » relit.
  useEffect(() => {
    void load();
  }, []);

  /** L’effet se voit tout de suite. Rejette si le cœur refuse, la valeur d’avant remise. */
  const save = async (patch: Partial<LiveSettings>) => {
    const previous = settings;
    setSettings((current) => current && { ...current, ...patch });
    try {
      setSettings(await saveLiveSettings(patch));
    } catch (failure) {
      setSettings(previous);
      throw failure;
    }
  };

  return { settings, error, reload: load, save };
}
