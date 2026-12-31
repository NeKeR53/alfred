/**
 * Raccourcis clavier d’Alfred que l’utilisateur peut changer (Réglages › Raccourcis) : un seul registre, lu par les
 * écouteurs, les info-bulles et la palette. Seuls les raccourcis changés sont enregistrés ; les autres suivent leur
 * valeur par défaut. Un cadre de page remonte ses combinaisons à la coquille (`frameShortcut`).
 */
import { useEffect, useEffectEvent } from "react";
import { formatShortcut, matchesShortcut, type ShortcutKeys, useSocle } from "socle-ui";
import { create } from "zustand";
import { messages } from "../i18n";
import { settingsCore } from "./core/settings";
import { useShell } from "./store";

const KEY = "shell.shortcuts";

/** Combinaison par défaut de chaque raccourci ; son nom est dans `shortcuts.actions` des libellés. */
export const SHORTCUTS = {
  palette: { keys: "Mod+K" },
  newConversation: { keys: "Mod+N" },
  dictation: { keys: "Mod+Shift+D" },
  renameConversation: { keys: "F2" },
} as const satisfies Record<string, { keys: string }>;

export type ShortcutId = keyof typeof SHORTCUTS;
export const SHORTCUT_IDS = Object.keys(SHORTCUTS) as ShortcutId[];

type FixedId = keyof ReturnType<typeof messages>["shortcuts"]["fixed"];

/** Combinaisons fixes, que l’utilisateur ne peut pas prendre : la clé du libellé de chacune. */
const FIXED_KEYS: Record<string, FixedId> = {
  "Mod+F": "find",
  "Mod+R": "refresh",
  F5: "refresh",
  "Mod+C": "copy",
  "Mod+X": "cut",
  "Mod+V": "paste",
  "Mod+A": "selectAll",
  "Mod+Z": "undo",
  "Mod+Shift+Z": "redo",
  "Mod+Y": "redo",
  "Mod+Enter": "send",
  "Mod+.": "detail",
  ...Object.fromEntries(Array.from({ length: 9 }, (_, index) => [`Mod+${index + 1}`, "views" as const])),
};

/** Combinaisons fixes à lire dans les Réglages : une par action, celle de ce système quand il y en a deux. */
export const fixedShortcuts = (): { id: FixedId; keys: string }[] => [
  { id: "find", keys: "Mod+F" },
  { id: "refresh", keys: "Mod+R" },
  { id: "copy", keys: "Mod+C" },
  { id: "cut", keys: "Mod+X" },
  { id: "paste", keys: "Mod+V" },
  { id: "selectAll", keys: "Mod+A" },
  { id: "undo", keys: "Mod+Z" },
  { id: "redo", keys: isMac() ? "Mod+Shift+Z" : "Mod+Y" },
  { id: "send", keys: "Enter" },
  { id: "detail", keys: "Mod+." },
  { id: "views", keys: "Mod+1" },
];

/** Libellé d’une combinaison fixe dans la langue de l’interface, ou `undefined`. */
function fixedShortcut(keys: string): string | undefined {
  const key = FIXED_KEYS[keys];
  return key ? messages().shortcuts.fixed[key] : undefined;
}

/** Nom d’un raccourci dans la langue de l’interface. */
export const shortcutText = (id: ShortcutId): string => messages().shortcuts.actions[id];

export type CustomShortcuts = Partial<Record<ShortcutId, string | null>>;

interface ShortcutsState {
  custom: CustomShortcuts;
  /** Les réglages enregistrés ont été lus : sans cela, en écrire un effacerait les autres. */
  loaded: boolean;
  load: () => Promise<void>;
  set: (id: ShortcutId, keys: string | null) => Promise<void>;
  /** Remplace tous les raccourcis changés : « Touches d’origine » (aucun), et son « Annuler ». */
  replace: (custom: CustomShortcuts) => Promise<void>;
}

/** Ne garde que ce qu’Alfred connaît : une action connue, une combinaison ou rien. */
function readCustom(stored: unknown): CustomShortcuts {
  if (typeof stored !== "object" || stored === null) return {};
  const custom: CustomShortcuts = {};
  for (const id of SHORTCUT_IDS) {
    const keys = (stored as Record<string, unknown>)[id];
    if (keys === null || typeof keys === "string") custom[id] = keys;
  }
  return custom;
}

export const useShortcuts = create<ShortcutsState>((set, get) => ({
  custom: {},
  loaded: false,

  async load() {
    set({ custom: readCustom(await settingsCore.settingsGet<unknown>({ key: KEY })), loaded: true });
  },

  /** Un refus rejette : la ligne des Réglages reprend l’ancienne valeur et le signale (D-204). */
  async set(id, keys) {
    if (!get().loaded) await get().load();
    const { [id]: _, ...others } = get().custom;
    await get().replace(keys === SHORTCUTS[id].keys ? others : { ...others, [id]: keys });
  },

  async replace(custom) {
    const previous = get().custom;
    set({ custom });
    try {
      await settingsCore.settingsSet({ key: KEY, value: Object.keys(custom).length ? custom : null });
    } catch (error) {
      set({ custom: previous });
      throw error;
    }
  },
}));

/** Le raccourci du moment ; nul si l’utilisateur l’a retiré. */
export function shortcutOf(id: ShortcutId, custom: CustomShortcuts = useShortcuts.getState().custom): string | null {
  const keys = custom[id];
  return keys === undefined ? SHORTCUTS[id].keys : keys;
}

export const useShortcutKeys = (id: ShortcutId): string | null => useShortcuts((state) => shortcutOf(id, state.custom));

/** Le raccourci tel qu’il se lit (« ⌘K », « Ctrl+K ») dans un texte ; le nom de l’action si l’utilisateur l’a retiré. */
export function useShortcutLabel(id: ShortcutId): string {
  const { messages: names } = useSocle();
  const keys = useShortcutKeys(id);
  return keys ? formatShortcut(keys, isMac(), names) : shortcutText(id);
}

/** L’action qui a déjà cette combinaison, autre que `id` (`null` : toutes, pour un raccourci hors de cette liste). */
export function shortcutOwner(keys: string, id: ShortcutId | null, custom: CustomShortcuts): string | undefined {
  const other = SHORTCUT_IDS.find((known) => known !== id && shortcutOf(known, custom) === keys);
  return other ? shortcutText(other) : fixedShortcut(keys);
}

export const isMac = () => {
  const platform = useShell.getState().info?.platform;
  if (platform) return platform === "macos";
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
};

const isShortcut = (id: ShortcutId, event: ShortcutKeys): boolean => matchesShortcut(event, shortcutOf(id), isMac());

/** Branche `action` sur le raccourci tant qu’elle est fournie. Une touche déjà traitée, ou répétée, est ignorée. */
export function useShortcut(id: ShortcutId, action: (() => void) | undefined): void {
  // La touche exécute toujours la dernière `action` reçue, sans rebrancher l’écoute à chaque affichage.
  const run = useEffectEvent(() => action?.());
  const active = action !== undefined;
  useEffect(() => {
    if (!active) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat || !isShortcut(id, event)) return;
      event.preventDefault();
      run();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [id, active]);
}
