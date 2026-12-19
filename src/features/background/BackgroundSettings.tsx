/**
 * Réglages › Arrière-plan (AP-1, `docs/agents-et-pastille.md`) : garder Alfred ouvert quand on ferme sa fenêtre, et
 * l’ouvrir à l’ouverture de session. Chaque interrupteur s’applique tout de suite ; si le cœur refuse, il revient à sa
 * valeur et un message le dit (SettingsPage, D-204). La dernière valeur connue s’affiche d’abord, puis se met à jour.
 */
import { useEffect, useState } from "react";
import { Alert, type SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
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
}

export type BackgroundPatch = Partial<Pick<BackgroundSettings, "keepOnClose" | "launchAtLogin">>;

export const readBackground = () => invoke<BackgroundSettings>("background.settings");
export const updateBackground = (patch: BackgroundPatch) => invoke<BackgroundSettings>("background.set", patch);

/** Les deux réglages, lus à l’ouverture de la rubrique ; la dernière valeur connue reste affichée pendant la relecture. */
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

  /** Rejette si le cœur refuse : l’interrupteur revient alors à sa valeur. */
  const update = async (patch: BackgroundPatch) => {
    setSettings(await updateBackground(patch));
  };

  return { settings, error, reload: load, update };
}

export function useBackgroundSections(): SettingsSection[] {
  const t = useT();
  const b = t.rubrics.background;
  const { settings, error, reload, update } = useBackgroundSettings();
  const loginError = settings?.launchAtLoginError ?? null;

  return [
    // En tête de la rubrique : rien n’a pu être lu, et aucune valeur n’est connue de ce lancement.
    ...(error
      ? [
          {
            id: "background-error",
            content: (
              <Alert tone="danger" title={b.notRead} action={{ label: t.common.retry, onPress: () => void reload() }}>
                {error}
              </Alert>
            ),
          },
        ]
      : []),
    {
      id: "background",
      settings: [
        {
          id: "keepOnClose",
          type: "switch",
          label: b.keepOnClose,
          description: b.keepOnCloseDescription,
          value: settings?.keepOnClose ?? true,
          isDisabled: !settings,
          onChange: (keepOnClose: boolean) => update({ keepOnClose }),
        },
        {
          id: "launchAtLogin",
          type: "switch",
          label: b.launchAtLogin,
          description: b.launchAtLoginDescription,
          value: settings?.launchAtLogin ?? false,
          // Un état inconnu ne se montre pas « éteint » qu’on pourrait allumer à l’aveugle.
          isDisabled: settings?.launchAtLogin == null,
          onChange: (launchAtLogin: boolean) => update({ launchAtLogin }),
        },
      ],
      content:
        loginError && !error ? (
          <Alert tone="danger" title={b.loginNotRead} action={{ label: t.common.retry, onPress: () => void reload() }}>
            {loginError}
          </Alert>
        ) : undefined,
    },
  ];
}
