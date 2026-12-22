/**
 * Réglages › Arrière-plan (AP-1, `docs/agents-et-pastille.md`) : garder Alfred ouvert quand on ferme sa fenêtre, et
 * l’ouvrir à l’ouverture de session. Chaque interrupteur s’applique tout de suite ; si le cœur refuse, il revient à sa
 * valeur et un message le dit (SettingsPage, D-204). La dernière valeur connue s’affiche d’abord, puis se met à jour.
 * Section « Pastille » (AP-10, AP-103) : l’interrupteur qui fait tourner ou non l’anneau de l’icône pour une activité en
 * arrière-plan ; ses raccourcis se règlent dans Réglages › Raccourcis (AP-34). Section « Conversation à la voix » (AP-12) :
 * silence de fin de phrase, délai d’arrêt, interruption par la voix.
 */
import { useEffect, useState } from "react";
import { Alert, type SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { useLastKnown } from "../../shell/lastKnown";
import { readActivitiesSetting, saveActivitiesSetting } from "../pill/activities";
import { type LiveSettings, readLiveSettings, saveLiveSettings } from "../pill/api";

/** Silences de fin de phrase et délais d’arrêt proposés (AP-12) ; le cœur borne toute autre valeur. */
const LIVE_SILENCES = ["600", "800", "900", "1200", "1600"] as const;
const LIVE_IDLES = ["15", "30", "60", "120", "0"] as const;
const LIVE_DEFAULTS: LiveSettings = { endSilenceMs: 900, idleSeconds: 0, bargeIn: true };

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

/** L’anneau de l’icône tourne ou non pour une activité en arrière-plan (AP-10) ; la dernière valeur connue s’affiche d’abord. */
export function usePillActivitiesSetting() {
  const [show, setShow] = useLastKnown<boolean | undefined>("pastille-activites", undefined);
  const [error, setError] = useState<string>();

  const load = async () => {
    try {
      setShow((await readActivitiesSetting()).show);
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
  const save = async (wanted: boolean) => {
    setShow((await saveActivitiesSetting(wanted)).show);
  };

  return { show, error, reload: load, save };
}

/** Réglages de la conversation vocale continue (AP-12) ; la dernière valeur connue s’affiche d’abord. */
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

  // biome-ignore lint/correctness/useExhaustiveDependencies: lu une fois à l’ouverture de la rubrique ; « Réessayer » relit.
  useEffect(() => {
    void load();
  }, []);

  /** Rejette si le cœur refuse : le choix revient alors à sa valeur. */
  const save = async (patch: Partial<LiveSettings>) => {
    setSettings(await saveLiveSettings(patch));
  };

  return { settings, error, reload: load, save };
}

/** Section « Conversation à la voix » (AP-12) : fin d’une phrase, arrêt sans parole, interruption par la voix. */
function useLiveSection(): SettingsSection {
  const t = useT();
  const p = t.pill.settings;
  const { settings, error, reload, save } = useLiveSettings();
  const shown = settings ?? LIVE_DEFAULTS;
  // Une valeur hors de la liste (réglée ailleurs) reste visible : elle n’est pas remplacée en silence.
  const silences = LIVE_SILENCES.map((id) => ({ id, label: p.liveSilences[id] }));
  const idles = LIVE_IDLES.map((id) => ({ id, label: p.liveIdles[id] }));
  return {
    id: "pillLive",
    title: p.live,
    description: p.liveDescription,
    settings: [
      {
        id: "liveSilence",
        type: "select",
        label: p.liveSilence,
        description: p.liveSilenceDescription,
        value: String(shown.endSilenceMs),
        options: silences.some((option) => option.id === String(shown.endSilenceMs))
          ? silences
          : [...silences, { id: String(shown.endSilenceMs), label: `${shown.endSilenceMs} ms` }],
        isDisabled: !settings,
        onChange: (value: string) => save({ endSilenceMs: Number(value) }),
      },
      {
        id: "liveIdle",
        type: "select",
        label: p.liveIdle,
        description: p.liveIdleDescription,
        value: String(shown.idleSeconds),
        options: idles.some((option) => option.id === String(shown.idleSeconds))
          ? idles
          : [...idles, { id: String(shown.idleSeconds), label: `${shown.idleSeconds} s` }],
        isDisabled: !settings,
        onChange: (value: string) => save({ idleSeconds: Number(value) }),
      },
      {
        id: "liveBargeIn",
        type: "switch",
        label: p.liveBargeIn,
        description: p.liveBargeInDescription,
        value: shown.bargeIn,
        isDisabled: !settings,
        onChange: (bargeIn: boolean) => save({ bargeIn }),
      },
    ],
    content: error ? (
      <Alert tone="danger" title={p.liveNotRead} action={{ label: t.common.retry, onPress: () => void reload() }}>
        {error}
      </Alert>
    ) : undefined,
  };
}

/** Section « Pastille » : les activités en arrière-plan. Ses raccourcis sont dans Réglages › Raccourcis (AP-34). */
function usePillSection(): SettingsSection {
  const t = useT();
  const p = t.pill.settings;
  const activities = usePillActivitiesSetting();
  return {
    id: "pill",
    title: p.title,
    description: p.description,
    settings: [
      {
        id: "pillActivities",
        type: "switch",
        label: p.showActivities,
        description: p.showActivitiesDescription,
        value: activities.show ?? true,
        isDisabled: activities.show === undefined,
        onChange: (show: boolean) => activities.save(show),
      },
    ],
    content: activities.error ? (
      <Alert
        tone="danger"
        title={p.activitiesNotRead}
        action={{ label: t.common.retry, onPress: () => void activities.reload() }}
      >
        {activities.error}
      </Alert>
    ) : undefined,
  };
}

export function useBackgroundSections(): SettingsSection[] {
  const t = useT();
  const b = t.rubrics.background;
  const { settings, error, reload, update } = useBackgroundSettings();
  const loginError = settings?.launchAtLoginError ?? null;
  const pill = usePillSection();
  const live = useLiveSection();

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
    pill,
    live,
  ];
}
