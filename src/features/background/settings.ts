/** Où vit Alfred, le garder ouvert quand on ferme sa fenêtre, l’ouvrir avec la session (AP-1, AP-126, `docs/agents-et-pastille.md`). */
import { useEffect, useState } from "react";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { useLastKnown } from "../../shell/lastKnown";

export interface BackgroundSettings {
  /** Fermer la fenêtre principale la cache au lieu de quitter. */
  keepOnClose: boolean;
  /** Alfred s’ouvre à l’ouverture de session ; `null` quand le système n’a pas pu le dire. */
  launchAtLogin: boolean | null;
  /** Pourquoi le système n’a pas pu le dire. */
  launchAtLoginError: string | null;
  /** Où vit Alfred sous Windows : près de l’heure, ou dans la barre avec les applications. `null` : pas de choix ici. */
  home: AlfredHome | null;
}

export type AlfredHome = "clock" | "bar";

export type BackgroundPatch = Partial<Pick<BackgroundSettings, "keepOnClose" | "launchAtLogin">> & {
  home?: AlfredHome;
};

export const readBackground = () => invoke<BackgroundSettings>("background.settings");
export const updateBackground = (patch: BackgroundPatch) => invoke<BackgroundSettings>("background.set", patch);

/** Les réglages, lus à l’ouverture de la rubrique ; la dernière valeur connue reste affichée pendant la relecture. */
export function useBackgroundSettings() {
  const [settings, setSettings] = useLastKnown<BackgroundSettings | undefined>("arriere-plan", undefined);
  const [error, setError] = useState<string>();

  const load = async () => {
    try {
      setSettings(await readBackground());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture de la rubrique ; « Réessayer » relit.
  useEffect(() => {
    void load();
  }, []);

  /** Rejette si le cœur refuse : le choix revient alors à sa valeur. */
  const update = async (patch: BackgroundPatch) => {
    setSettings(await updateBackground(patch));
  };

  return { settings, error, reload: load, update };
}
