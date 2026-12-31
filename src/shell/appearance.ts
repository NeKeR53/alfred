/**
 * Thème, langue, taille du texte et rangement des agents près de l’heure : des préférences de l’utilisateur, communes à tous les espaces de travail.
 * Elles sont gardées par le cœur comme le mode clair ou sombre (`settings.set`, clés `appearance.*`) ; les thèmes de
 * l’utilisateur sont des fichiers JSON du dossier `themes` des données d’Alfred (`user_themes.rs`).
 *
 * L’écran ne les attend pas : la dernière apparence connue est gardée dans la vue web (`alfred.appearance`) et
 * s’applique dès le premier rendu ; la réponse du cœur la remplace. Les autres fenêtres d’Alfred suivent un changement
 * par l’événement `storage` de cette même clé.
 */

import {
  type CompanionAgentsLayout,
  clampTextScale,
  findSocleTheme,
  isSocleLocale,
  parseTheme,
  SOCLE_THEMES,
  type SocleLocale,
  type SocleTheme,
  serializeTheme,
  socleMessages,
} from "socle-ui";
import { create } from "zustand";
import { messages, setLocale as setInterfaceLocale } from "../i18n";
import { errorMessage } from "../lib/errors";
import { localStore } from "../lib/localStore";
import { settingsCore } from "./core/settings";
import { notify } from "./notifications";

const APPEARANCE_KEYS = {
  locale: "appearance.locale",
  textScale: "appearance.textScale",
  agentsLayout: "appearance.agentsLayout",
  keepMinutes: "notifications.keepMinutes",
  theme: "appearance.socleTheme",
} as const;

/** Thème prêt du rendu de base (le premier de `SOCLE_THEMES`). */
export const BASE_THEME = SOCLE_THEMES[0]?.name ?? "neutre";

const CACHE_KEY = "alfred.appearance";

/** Thème de l’utilisateur lu dans son dossier : le thème, ou la raison pour laquelle il n’a pas pu l’être. */
export interface UserTheme {
  file: string;
  theme: SocleTheme | null;
  /** Écarts relevés par `parseTheme` (valeurs refusées, clés inconnues) ou erreur de lecture. */
  issues: string[];
}

interface Cached {
  locale: SocleLocale;
  textScale: number;
  /** Les agents près de l’heure : sur une ligne, ou en demi-cercle autour de l’icône (AP-160). */
  agentsLayout: CompanionAgentsLayout;
  /** Minutes qu’une notification passe dans la liste quand elle n’attend rien (AP-176). */
  keepMinutes: number;
  themeName: string;
  /** Thème actif complet (aucun pour le rendu de base), pour l’afficher avant que les thèmes de l’utilisateur soient lus. */
  theme?: SocleTheme;
}

interface AppearanceState extends Cached {
  /** `undefined` tant que le dossier des thèmes n’a pas été lu. */
  userThemes: UserTheme[] | undefined;
  /** Lecture du dossier des thèmes en échec : dit, jamais pris pour un dossier vide. */
  themesError: string | null;
  themesFolder: string | null;
  load: () => Promise<void>;
  reloadThemes: () => Promise<void>;
  setLocale: (locale: SocleLocale) => Promise<void>;
  setTextScale: (scale: number) => Promise<void>;
  setAgentsLayout: (layout: CompanionAgentsLayout) => Promise<void>;
  setKeepMinutes: (minutes: number) => Promise<void>;
  setThemeName: (name: string) => Promise<void>;
  /** Enregistre un thème de l’utilisateur (crée ou remplace son fichier) ; rejette en cas de refus. */
  saveTheme: (theme: SocleTheme) => Promise<void>;
  deleteTheme: (name: string) => Promise<void>;
}

const isAgentsLayout = (value: unknown): value is CompanionAgentsLayout => value === "line" || value === "arc";

/** Durées proposées dans les Réglages, en minutes ; une heure par défaut. */
export const KEEP_MINUTES = [30, 60, 240, 1440] as const;
const DEFAULT_KEEP = 60;
const isKeep = (value: unknown): value is number => typeof value === "number" && value >= 1 && value <= 10_080;

function readCache(): Partial<Cached> {
  try {
    const text = localStore.read(CACHE_KEY);
    if (!text) return {};
    const value = JSON.parse(text) as Partial<Cached>;
    const theme = value.theme ? (parseTheme(value.theme).theme ?? undefined) : undefined;
    return {
      locale: isSocleLocale(value.locale) ? value.locale : undefined,
      textScale: typeof value.textScale === "number" ? clampTextScale(value.textScale) : undefined,
      agentsLayout: isAgentsLayout(value.agentsLayout) ? value.agentsLayout : undefined,
      keepMinutes: isKeep(value.keepMinutes) ? value.keepMinutes : undefined,
      themeName: typeof value.themeName === "string" ? value.themeName : undefined,
      theme,
    };
  } catch (error) {
    console.warn("Dernière apparence connue illisible :", error);
    return {};
  }
}

function writeCache(state: Cached) {
  try {
    const { locale, textScale, agentsLayout, keepMinutes, themeName, theme } = state;
    const kept = { locale, textScale, agentsLayout, keepMinutes, themeName, theme };
    localStore.write(CACHE_KEY, JSON.stringify(kept));
  } catch (error) {
    console.warn("Dernière apparence connue non gardée :", error);
  }
}

/** Thème d’après son nom : un thème de l’utilisateur passe avant un thème prêt du même nom. */
export function resolveTheme(name: string, userThemes: UserTheme[] | undefined): SocleTheme | undefined {
  return userThemes?.find((entry) => entry.theme?.name === name)?.theme ?? findSocleTheme(name);
}

/** Thème à poser sur `SocleProvider` : aucun pour le rendu de base, le dernier connu tant que le sien n’est pas lu. */
function activeTheme(state: Cached & { userThemes?: UserTheme[] }): SocleTheme | undefined {
  if (state.themeName === BASE_THEME) return undefined;
  const found = resolveTheme(state.themeName, state.userThemes);
  if (found) return found;
  return state.theme?.name === state.themeName ? state.theme : undefined;
}

const keep = (key: string, value: unknown, title: string) =>
  settingsCore.settingsSet({ key, value }).catch((error: unknown) => {
    notify({ title, description: errorMessage(error), tone: "error", dedupeKey: `préférence:${key}` });
  });

const cached = readCache();
const initial: Cached = {
  locale: cached.locale ?? "fr",
  textScale: cached.textScale ?? 1,
  agentsLayout: cached.agentsLayout ?? "line",
  keepMinutes: cached.keepMinutes ?? DEFAULT_KEEP,
  themeName: cached.themeName ?? BASE_THEME,
};
initial.theme = activeTheme({ ...initial, theme: cached.theme });
setInterfaceLocale(initial.locale);

interface ThemeList {
  folder: string;
  themes: Array<{ file: string; content: unknown; error?: string }>;
}

export const useAppearanceStore = create<AppearanceState>((set, get) => {
  /** Applique un changement à l’écran tout de suite et le garde pour le prochain lancement. */
  const apply = (next: Partial<Cached>) => {
    set(next);
    const state = get();
    const theme = activeTheme(state);
    if (theme !== state.theme) set({ theme });
    setInterfaceLocale(state.locale);
    writeCache({ ...state, theme });
  };

  return {
    ...initial,
    userThemes: undefined,
    themesError: null,
    themesFolder: null,

    async load() {
      const started = get();
      const themes = get().reloadThemes();
      try {
        const values = await settingsCore.settingsGetMany<Record<string, unknown>>({
          keys: Object.values(APPEARANCE_KEYS),
        });
        // Choisi entre-temps par l’utilisateur : ce qui est à l’écran reste.
        const changed: Partial<Cached> = {};
        const locale = values[APPEARANCE_KEYS.locale];
        if (get().locale === started.locale) changed.locale = isSocleLocale(locale) ? locale : "fr";
        const scale = values[APPEARANCE_KEYS.textScale];
        if (get().textScale === started.textScale)
          changed.textScale = typeof scale === "number" ? clampTextScale(scale) : 1;
        const layout = values[APPEARANCE_KEYS.agentsLayout];
        if (get().agentsLayout === started.agentsLayout)
          changed.agentsLayout = isAgentsLayout(layout) ? layout : "line";
        const minutes = values[APPEARANCE_KEYS.keepMinutes];
        if (get().keepMinutes === started.keepMinutes) changed.keepMinutes = isKeep(minutes) ? minutes : DEFAULT_KEEP;
        const name = values[APPEARANCE_KEYS.theme];
        if (get().themeName === started.themeName)
          changed.themeName = typeof name === "string" && name ? name : BASE_THEME;
        apply(changed);
      } catch (error) {
        // Préférences non lues : la dernière apparence connue reste à l’écran.
        console.warn("Apparence non lue :", error);
      }
      await themes;
    },

    async reloadThemes() {
      try {
        const list = await settingsCore.themesList<ThemeList>();
        const userThemes = list.themes.map((entry): UserTheme => {
          if (entry.error) return { file: entry.file, theme: null, issues: [entry.error] };
          const parsed = parseTheme(entry.content, socleMessages(get().locale));
          return { file: entry.file, theme: parsed.theme, issues: parsed.issues };
        });
        set({ userThemes, themesError: null, themesFolder: list.folder });
        apply({});
      } catch (error) {
        set({ themesError: errorMessage(error) });
      }
    },

    async setLocale(locale) {
      apply({ locale });
      await keep(APPEARANCE_KEYS.locale, locale, messages().appearance.notSaved);
    },

    async setTextScale(scale) {
      const textScale = clampTextScale(scale);
      apply({ textScale });
      await keep(APPEARANCE_KEYS.textScale, textScale, messages().appearance.notSaved);
    },

    async setAgentsLayout(agentsLayout) {
      apply({ agentsLayout });
      await keep(APPEARANCE_KEYS.agentsLayout, agentsLayout, messages().appearance.notSaved);
    },

    async setKeepMinutes(keepMinutes) {
      apply({ keepMinutes });
      await keep(APPEARANCE_KEYS.keepMinutes, keepMinutes, messages().appearance.notSaved);
    },

    async setThemeName(themeName) {
      apply({ themeName });
      await keep(APPEARANCE_KEYS.theme, themeName, messages().appearance.notSaved);
    },

    async saveTheme(theme) {
      await settingsCore.themesSave({ name: theme.name, content: serializeTheme(theme) });
      // Effet visible tout de suite : la liste prend le thème avant la relecture du dossier.
      const others = (get().userThemes ?? []).filter((entry) => entry.theme?.name !== theme.name);
      set({ userThemes: [...others, { file: `${theme.name}.json`, theme, issues: [] }] });
      apply({});
      void get().reloadThemes();
    },

    async deleteTheme(name) {
      const before = get().userThemes;
      const wasActive = get().themeName === name;
      set({ userThemes: before?.filter((entry) => entry.theme?.name !== name) });
      if (wasActive) apply({ themeName: BASE_THEME });
      try {
        await settingsCore.themesDelete({ name });
        if (wasActive) await keep(APPEARANCE_KEYS.theme, BASE_THEME, messages().appearance.notSaved);
      } catch (error) {
        // Refusé : le thème revient, et le choix d’avant aussi.
        set({ userThemes: before });
        if (wasActive) apply({ themeName: name });
        throw error;
      }
    },
  };
});

/** Une autre fenêtre d’Alfred a changé l’apparence : celle-ci la suit. */
if (typeof window !== "undefined") {
  window.addEventListener("storage", (event) => {
    if (event.key !== CACHE_KEY) return;
    const next = readCache();
    const state = useAppearanceStore.getState();
    const changed: Partial<Cached> = {};
    if (next.locale && next.locale !== state.locale) changed.locale = next.locale;
    if (next.textScale !== undefined && next.textScale !== state.textScale) changed.textScale = next.textScale;
    if (next.agentsLayout && next.agentsLayout !== state.agentsLayout) changed.agentsLayout = next.agentsLayout;
    if (next.keepMinutes && next.keepMinutes !== state.keepMinutes) changed.keepMinutes = next.keepMinutes;
    // Un thème modifié garde son nom : ses couleurs se comparent aussi, dans un ordre fixe.
    const edited = next.theme && state.theme && serializeTheme(next.theme) !== serializeTheme(state.theme);
    if (next.themeName && (next.themeName !== state.themeName || edited)) {
      changed.themeName = next.themeName;
      changed.theme = next.theme;
    }
    if (Object.keys(changed).length === 0) return;
    useAppearanceStore.setState(changed);
    if (changed.locale) setInterfaceLocale(changed.locale);
    // Thème de l’utilisateur nouveau ou modifié : la liste gardée ici ne l’a pas encore, elle est relue.
    if (changed.theme && (edited || !resolveTheme(changed.themeName ?? "", state.userThemes)))
      void state.reloadThemes();
  });
}

/**
 * Apparence passée dans l’adresse d’un cadre de page, pour son premier rendu : la langue, la taille du texte et le
 * nom d’un thème prêt. Un thème de l’utilisateur arrive avec le contexte du cadre (`frameContext`).
 */
export function appearanceQuery(): { locale: SocleLocale; textScale: number; socleTheme: string | null } {
  const { locale, textScale, theme } = useAppearanceStore.getState();
  return { locale, textScale, socleTheme: theme && findSocleTheme(theme.name) ? theme.name : null };
}
