/**
 * Rubrique « Apparence » des Réglages : la langue, le mode clair ou sombre, le thème, la densité, la couleur d’accent
 * et la taille du texte ; puis les thèmes de l’utilisateur (créer, modifier, dupliquer, importer, exporter,
 * supprimer). La langue, la taille du texte et le thème valent pour toute l’app (`shell/appearance.ts`) ; l’accent
 * est celui de l’espace de travail ouvert, et passe avant celui du thème.
 */
import { Copy, Download, FolderOpen, Pencil, Plus, Upload } from "lucide-react";
import { lazy, Suspense, useState } from "react";
import {
  Alert,
  accentIssues,
  Button,
  ColorPicker,
  type ColorScheme,
  isSocleLocale,
  Modal,
  parseTheme,
  type SettingsSection,
  Slider,
  SOCLE_LOCALES,
  SOCLE_THEMES,
  type SocleMessages,
  type SocleTheme,
  serializeTheme,
  socleMessages,
  TEXT_SCALE,
  themeDisplayName,
  useSocle,
} from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, pickFiles, pickSaveFile } from "../../lib/native";
import { SECTION_COLORS, type SectionColor } from "../../lib/types";
import { accentColor } from "../../runtime/accent";
import { BASE_THEME, type UserTheme, useAppearanceStore } from "../../shell/appearance";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";

// L’éditeur de thème n’est chargé qu’à l’ouverture de sa fenêtre (AGENTS.md, « Montage »).
const ThemeEditorModal = lazy(() => import("./ThemeEditorModal").then((m) => ({ default: m.ThemeEditorModal })));

const icon = (Icon: typeof Plus) => <Icon size={16} aria-hidden="true" />;

/** Nom d’accent d’Alfred (`teal`…) ou couleur libre (`#2a78d6`). */
const isHex = (value: string | null | undefined): value is string => Boolean(value && /^#[0-9a-f]{6}$/i.test(value));

export function accentLabel(t: AlfredMessages, accent: string): string {
  if (isHex(accent)) return t.appearance.accentCustomValue(accent);
  return t.appearance.accentColors[accent as SectionColor] ?? accent;
}

/** Thème de départ d’un nouveau thème : une copie du thème choisi, sous un autre nom. */
export function themeCopy(theme: SocleTheme, label: string): SocleTheme {
  return { ...structuredClone(theme), label, name: slug(label) };
}

/** Nom tiré d’un libellé comme le fait `ThemeEditor` : minuscules, sans accent, tirets. */
function slug(label: string): string {
  return (
    label
      .normalize("NFD")
      .replace(/[̀-ͯ]/g, "")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 64) || "theme"
  );
}

/**
 * Mode clair ou sombre, densité et couleur d’accent ; repris par l’accueil. Alfred garde le mode (`appearance.theme`,
 * transmis aux pages des modules) et Socle le reçoit aussi ; la densité est un choix de Socle, mémorisé par lui.
 */
export function useAppearance() {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const theme = useShell((state) => state.theme);
  const followsSystem = useShell((state) => state.themeFollowsSystem);
  const setTheme = useShell((state) => state.setTheme);
  const socle = useSocle();
  const scheme: ColorScheme = followsSystem ? "system" : theme;

  const changeScheme = (next: string) => {
    const chosen: ColorScheme = next === "light" || next === "dark" ? next : "system";
    setTheme(chosen === "system" ? null : chosen);
    socle.setColorScheme(chosen);
  };

  /** Un échec rejette la promesse : la ligne de réglage reprend l’ancienne valeur et le signale (D-204). */
  const changeAccent = async (next: string) => {
    const accent = next === "default" ? null : next;
    await invoke("space.updateLayout", {
      accent,
      message: accent ? `Couleur d’accent : ${accentLabel(messages(), accent)}` : "Couleur d’accent par défaut",
    });
    await useShell.getState().refresh();
  };

  const accent = snapshot?.accent ?? "default";
  return {
    scheme,
    changeScheme,
    schemeOptions: [
      { id: "system", label: t.appearance.modeSystem },
      { id: "light", label: t.appearance.modeLight },
      { id: "dark", label: t.appearance.modeDark },
    ],
    density: socle.density,
    changeDensity: (next: string) => socle.setDensity(next === "web" ? "web" : "desktop"),
    densityOptions: [
      { id: "desktop", label: t.appearance.densityCompact },
      { id: "web", label: t.appearance.densityComfortable },
    ],
    accent: isHex(accent) ? CUSTOM : accent,
    customAccent: isHex(accent) ? accent : null,
    changeAccent,
    accentOptions: [
      { id: "default", label: t.appearance.accentDefault },
      ...SECTION_COLORS.map((color) => ({ id: color, label: t.appearance.accentColors[color] })),
      { id: CUSTOM, label: isHex(accent) ? t.appearance.accentCustomValue(accent) : t.appearance.accentCustom },
    ],
    hasSpace: Boolean(snapshot),
  };
}

/** Choix « Personnalisée… » de la couleur d’accent : il ouvre le nuancier. */
export const CUSTOM = "custom";

/** Fenêtre de la couleur d’accent libre : nuancier des huit accents et code hexadécimal, refusée si illisible. */
function CustomAccentModal({
  initial,
  onClose,
  onApply,
}: {
  initial: string | null;
  onClose: () => void;
  onApply: (hex: string) => Promise<void>;
}) {
  const t = useT();
  const { locale } = useSocle();
  const [value, setValue] = useState(initial ?? accentColor("blue") ?? "");
  const [busy, setBusy] = useState(false);
  const issues = isHex(value) ? accentIssues(value, socleMessages(locale)) : [];
  const colors = SECTION_COLORS.map((color) => ({
    value: accentColor(color) ?? "",
    name: t.appearance.accentColors[color],
  }));
  const apply = async () => {
    setBusy(true);
    try {
      await onApply(value.toLowerCase());
      onClose();
    } catch (failure) {
      notify({ title: t.appearance.accentNotChanged, description: errorMessage(failure), tone: "error" });
    }
    setBusy(false);
  };
  return (
    <Modal
      isOpen
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={t.appearance.customTitle}
      description={t.appearance.customDescription}
      isBusy={busy}
      footer={
        <>
          <Button variant="secondary" onPress={onClose}>
            {t.common.cancel}
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            isDisabled={!isHex(value) || issues.length > 0}
            onPress={() => void apply()}
          >
            {t.common.apply}
          </Button>
        </>
      }
    >
      <ColorPicker label={t.appearance.customPicker} colors={colors} value={value} onChange={setValue} allowsCustom />
      {issues.length ? (
        <Alert announce tone="warning" title={t.appearance.customRefused}>
          {issues.join(" ")}
        </Alert>
      ) : null}
    </Modal>
  );
}

/** Taille du texte : appliquée au relâché du curseur et à chaque touche, pas pendant le glissé. */
function TextScaleSlider() {
  const t = useT();
  const textScale = useAppearanceStore((state) => state.textScale);
  const setTextScale = useAppearanceStore((state) => state.setTextScale);
  const [shown, setShown] = useState<number>();
  return (
    <Slider
      label={t.appearance.textScale}
      hideLabel
      minValue={TEXT_SCALE.min}
      maxValue={TEXT_SCALE.max}
      step={TEXT_SCALE.step}
      showSteps
      formatOptions={{ style: "percent", maximumFractionDigits: 0 }}
      value={shown ?? textScale}
      onChange={(value) => setShown(typeof value === "number" ? value : value[0])}
      onChangeEnd={(value) => {
        setShown(undefined);
        void setTextScale(typeof value === "number" ? value : value[0]);
      }}
    />
  );
}

type Editing = { theme: SocleTheme; original: string | null; issues: string[] };

/** Importe un thème : le fichier choisi est relu par `parseTheme`, puis ouvert dans l’éditeur avant d’être gardé. */
export async function importTheme(): Promise<{ theme: SocleTheme; issues: string[] } | null> {
  const t = messages();
  const [path] = await pickFiles(t.appearance.importDialog, { extensions: ["json"] });
  if (!path) return null;
  try {
    const text = await invoke<string>("themes.read", { path });
    const parsed = parseTheme(text, socleMessages(useAppearanceStore.getState().locale));
    if (!parsed.theme) throw new Error([t.appearance.importNotTheme, ...parsed.issues].join(" "));
    return { theme: parsed.theme, issues: parsed.issues };
  } catch (failure) {
    notify({ title: t.appearance.importFailed, description: errorMessage(failure), tone: "error" });
    return null;
  }
}

/** Exporte un thème dans un fichier JSON choisi par l’utilisateur (format `socle-theme/1`). */
export async function exportTheme(theme: SocleTheme): Promise<void> {
  const t = messages();
  const destination = await pickSaveFile(t.appearance.exportDialog, `${theme.name}.json`);
  if (!destination) return;
  try {
    await invoke("themes.export", { destination, content: serializeTheme(theme) });
    notify({ title: t.appearance.exported, description: destination, tone: "success" });
  } catch (failure) {
    notify({ title: t.appearance.notExported, description: errorMessage(failure), tone: "error" });
  }
}

function themeRow(
  t: AlfredMessages,
  names: Pick<SocleMessages, "themePresetNames">,
  entry: UserTheme,
  active: string,
  actions: { use: (name: string) => void; edit: (theme: SocleTheme) => void; remove: (theme: SocleTheme) => void },
) {
  const theme = entry.theme;
  if (!theme) {
    return {
      id: `file:${entry.file}`,
      type: "item" as const,
      label: entry.file,
      description: entry.issues.join(" "),
      tags: [{ label: t.appearance.unreadable, tone: "danger" as const }],
    };
  }
  const label = themeDisplayName(theme, names);
  // Un seul état, dans la colonne d’état ; les valeurs ignorées se lisent aussi dans la description.
  const tags =
    theme.name === active
      ? [{ label: t.appearance.inUse, tone: "success" as const }]
      : entry.issues.length
        ? [{ label: t.appearance.ignoredValues(entry.issues.length), tone: "warning" as const }]
        : [];
  return {
    id: `theme:${theme.name}`,
    type: "item" as const,
    label,
    description: entry.issues.length ? entry.issues.join(" ") : entry.file,
    tags,
    actions: [
      {
        id: "use",
        label: t.appearance.use,
        isHidden: theme.name === active,
        onPress: () => actions.use(theme.name),
      },
      { id: "edit", label: t.appearance.edit, icon: icon(Pencil), onPress: () => actions.edit(theme) },
      {
        id: "duplicate",
        label: t.appearance.duplicate,
        icon: icon(Copy),
        onPress: () => actions.edit(themeCopy(theme, t.appearance.copyOf(label))),
      },
      { id: "export", label: t.appearance.export, icon: icon(Download), onPress: () => exportTheme(theme) },
      {
        id: "delete",
        label: t.appearance.delete,
        danger: true,
        confirm: {
          title: t.appearance.deleteTitle(label),
          message: t.appearance.deleteMessage,
          confirmLabel: t.appearance.delete,
        },
        onPress: () => actions.remove(theme),
      },
    ],
  };
}

/** Section de la fenêtre d’un thème ouvert : elle suit la rubrique « Thèmes personnels ». */
export const THEME_WINDOW = "theme-window";

/** Rubrique « Apparence » : langue, mode, thème, densité, accent ; taille du texte ; thèmes de l’utilisateur. */
export function useAppearanceSections(): SettingsSection[] {
  const t = useT();
  const appearance = useAppearance();
  const locale = useAppearanceStore((state) => state.locale);
  const setLocale = useAppearanceStore((state) => state.setLocale);
  const themeName = useAppearanceStore((state) => state.themeName);
  const setThemeName = useAppearanceStore((state) => state.setThemeName);
  const userThemes = useAppearanceStore((state) => state.userThemes);
  const themesError = useAppearanceStore((state) => state.themesError);
  const themesFolder = useAppearanceStore((state) => state.themesFolder);
  const reloadThemes = useAppearanceStore((state) => state.reloadThemes);
  const deleteTheme = useAppearanceStore((state) => state.deleteTheme);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [customAccent, setCustomAccent] = useState(false);
  const names = socleMessages(locale);

  const valid = (userThemes ?? []).flatMap((entry) => (entry.theme ? [entry.theme] : []));
  const known =
    SOCLE_THEMES.some((theme) => theme.name === themeName) || valid.some((theme) => theme.name === themeName);
  const edit = (theme: SocleTheme, issues: string[] = []) =>
    setEditing({
      theme,
      original: valid.some((candidate) => candidate.name === theme.name) ? theme.name : null,
      issues,
    });
  const remove = async (theme: SocleTheme) => {
    try {
      await deleteTheme(theme.name);
      notify({ title: t.appearance.deleted, description: themeDisplayName(theme, names), tone: "success" });
    } catch (failure) {
      notify({ title: t.appearance.notDeleted, description: errorMessage(failure), tone: "error" });
      throw failure;
    }
  };
  const startFrom = () => {
    const current =
      valid.find((theme) => theme.name === themeName) ?? SOCLE_THEMES.find((theme) => theme.name === themeName);
    edit(themeCopy(current ?? SOCLE_THEMES[0] ?? { name: BASE_THEME }, t.appearance.newThemeLabel));
  };
  const imported = async () => {
    const result = await importTheme();
    if (result) edit(result.theme, result.issues);
  };

  const themeOptions = [
    {
      title: t.appearance.readyThemes,
      options: SOCLE_THEMES.map((theme) => ({ id: theme.name, label: themeDisplayName(theme, names) })),
    },
    ...(valid.length
      ? [
          {
            title: t.appearance.yourThemes,
            options: valid.map((theme) => ({ id: theme.name, label: themeDisplayName(theme, names) })),
          },
        ]
      : []),
  ];

  return [
    {
      id: "appearance",
      title: t.appearance.title,
      hint: t.appearance.description,
      settings: [
        {
          id: "language",
          type: "select",
          label: t.appearance.language,
          description: t.appearance.languageDescription,
          value: locale,
          options: SOCLE_LOCALES.map((entry) => ({ id: entry.id, label: entry.label })),
          onChange: (id: string) => (isSocleLocale(id) ? setLocale(id) : undefined),
        },
        {
          id: "theme",
          type: "select",
          label: t.appearance.mode,
          description: t.appearance.modeDescription,
          value: appearance.scheme,
          options: appearance.schemeOptions,
          onChange: appearance.changeScheme,
        },
        {
          id: "socle-theme",
          type: "select",
          label: t.appearance.theme,
          description: t.appearance.themeDescription,
          value: known ? themeName : BASE_THEME,
          options: themeOptions,
          onChange: (id: string) => setThemeName(id),
        },
        {
          id: "density",
          type: "select",
          label: t.appearance.density,
          description: t.appearance.densityDescription,
          value: appearance.density,
          options: appearance.densityOptions,
          onChange: appearance.changeDensity,
        },
        {
          id: "accent",
          type: "select",
          label: t.appearance.accent,
          description: t.appearance.accentDescription,
          value: appearance.accent,
          options: appearance.accentOptions,
          isDisabled: !appearance.hasSpace,
          onChange: (id: string) => {
            if (id !== CUSTOM) return appearance.changeAccent(id);
            setCustomAccent(true);
          },
        },
      ],
      content: customAccent ? (
        <CustomAccentModal
          initial={appearance.customAccent}
          onClose={() => setCustomAccent(false)}
          onApply={appearance.changeAccent}
        />
      ) : null,
    },
    {
      id: "text-scale",
      title: t.appearance.textScale,
      hint: t.appearance.textScaleDescription,
      content: <TextScaleSlider />,
    },
    {
      id: "themes",
      title: t.appearance.themesTitle,
      statusColumn: true,
      hint: themesFolder ? t.appearance.themesDescription(themesFolder) : t.appearance.themesDescriptionShort,
      isLoading: userThemes === undefined && !themesError,
      actions: [
        { id: "create", label: t.appearance.createTheme, icon: icon(Plus), onPress: startFrom },
        { id: "import", label: t.appearance.importTheme, icon: icon(Upload), onPress: imported },
        {
          id: "folder",
          label: t.appearance.openFolder,
          icon: icon(FolderOpen),
          isHidden: !themesFolder,
          onPress: async () => {
            try {
              await invoke("files.reveal", { path: themesFolder });
            } catch (failure) {
              notify({ title: t.appearance.folderNotShown, description: errorMessage(failure), tone: "error" });
            }
          },
        },
      ],
      emptyMessage: userThemes && !themesError ? t.appearance.noThemes : undefined,
      settings: (userThemes ?? []).map((entry) =>
        themeRow(t, names, entry, themeName, {
          use: (name) => void setThemeName(name),
          edit: (theme) => edit(theme),
          remove,
        }),
      ),
      content: themesError ? (
        <Alert
          announce
          tone="danger"
          title={t.appearance.themesError}
          action={{ label: t.common.retry, onPress: () => void reloadThemes() }}
        >
          {themesError}
        </Alert>
      ) : undefined,
    },
    // La fenêtre va dans sa propre section, à la fin : l’ouvrir ne change rien à la liste, ni à son état vide.
    ...(editing
      ? [
          {
            id: THEME_WINDOW,
            content: (
              <Suspense fallback={null}>
                <ThemeEditorModal
                  initial={editing.theme}
                  original={editing.original}
                  importIssues={editing.issues}
                  onClose={() => setEditing(null)}
                />
              </Suspense>
            ),
          },
        ]
      : []),
  ];
}
