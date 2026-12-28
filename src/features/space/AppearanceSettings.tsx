/**
 * Rubrique « Apparence » des Réglages : le mode clair ou sombre et les thèmes en images, la couleur d’accent, la taille
 * du texte, l’écart des lignes et la langue. Tout vient de la mémoire : aucune lecture n’est attendue. Les thèmes de
 * l’utilisateur se créent, se reçoivent, s’envoient et se suppriment dans l’éditeur de thème. L’accent est celui de
 * l’espace ouvert, et passe avant celui du thème ; le reste vaut pour toute l’app (`shell/appearance.ts`).
 */
import { Ellipsis, MonitorCog, Moon, Pencil, Rainbow, Rows3, Rows4, Sun } from "lucide-react";
import { lazy, type ReactNode, Suspense, useRef, useState } from "react";
import {
  Alert,
  accentIssues,
  ColorPicker,
  type ColorScheme,
  isSocleLocale,
  List,
  parseTheme,
  type SettingsSection,
  SOCLE_LOCALES,
  SOCLE_THEMES,
  type SocleTheme,
  Stack,
  serializeTheme,
  socleMessages,
  TEXT_SCALE,
  Text,
  ThemePreview,
  themeDisplayName,
  useSocle,
} from "socle-ui";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { formatNumber } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, pickFiles, pickSaveFile } from "../../lib/native";
import { SECTION_COLORS, type SectionColor } from "../../lib/types";
import { accentColor } from "../../runtime/accent";
import { BASE_THEME, KEEP_MINUTES, useAppearanceStore } from "../../shell/appearance";
import { notify } from "../../shell/notifications";
import { soclePlatform } from "../../shell/socle";
import { useShell } from "../../shell/store";

// L’éditeur de thème n’est chargé qu’à l’ouverture de sa fenêtre (AGENTS.md, « Montage »).
const ThemeEditorModal = lazy(() => import("./ThemeEditorModal").then((m) => ({ default: m.ThemeEditorModal })));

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

/** Pastilles de l’accent : les huit d’Alfred, sous leur couleur. */
const ACCENTS = SECTION_COLORS.map((name) => ({ name, value: accentColor(name) ?? "" }));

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

  const accent = snapshot?.accent ?? "default";
  return {
    scheme,
    changeScheme,
    schemeOptions: [
      { id: "light", label: t.appearance.modeLight },
      { id: "dark", label: t.appearance.modeDark },
      { id: "system", label: t.appearance.modeSystem },
    ],
    density: socle.density,
    changeDensity: (next: string) => socle.setDensity(next === "web" ? "web" : "desktop"),
    accent,
    accentOptions: [
      { id: "default", label: t.appearance.accentDefault },
      ...SECTION_COLORS.map((color) => ({ id: color, label: t.appearance.accentColors[color] })),
      ...(isHex(accent) ? [{ id: accent, label: t.appearance.accentCustomValue(accent) }] : []),
    ],
    hasSpace: Boolean(snapshot),
  };
}

/** Écrit l’accent de l’espace ouvert (`default` : celui du thème). Un échec rejette la promesse. */
export async function changeAccent(next: string): Promise<void> {
  const accent = next === "default" ? null : next;
  await invoke("space.updateLayout", {
    accent,
    message: accent ? `Couleur d’accent : ${accentLabel(messages(), accent)}` : "Couleur d’accent par défaut",
  });
  await useShell.getState().refresh();
}

/** Pastilles d’accent. Une couleur libre trop peu contrastée est refusée, avec sa raison. */
function AccentRow({ accent, isDisabled }: { accent: string; isDisabled: boolean }) {
  const t = useT();
  const { locale } = useSocle();
  // Le choix se voit tout de suite ; l’accent de l’espace le remplace une fois écrit, ou refusé.
  const [chosen, setChosen] = useState<string>();
  const [refused, setRefused] = useState<string[]>([]);
  /** La dernière couleur demandée pendant une écriture : une seule écriture à la fois, la dernière gagne. */
  const wanted = useRef<string | undefined>(undefined);
  const isWriting = useRef(false);

  const write = async () => {
    isWriting.current = true;
    while (wanted.current !== undefined) {
      const next = wanted.current;
      wanted.current = undefined;
      await changeAccent(next).catch((failure: unknown) =>
        notify({ title: t.appearance.accentNotChanged, description: errorMessage(failure), tone: "error" }),
      );
    }
    isWriting.current = false;
    setChosen(undefined);
  };
  const choose = (next: string) => {
    const issues = isHex(next) ? accentIssues(next, socleMessages(locale)) : [];
    setRefused(issues);
    if (issues.length) return;
    setChosen(next);
    wanted.current = next;
    if (!isWriting.current) void write();
  };

  const shown = chosen ?? accent;
  return (
    <Stack gap={12}>
      <ColorPicker
        label={t.appearance.accent}
        hideLabel
        size="lg"
        colors={ACCENTS.map(({ name, value }) => ({ value, name: t.appearance.accentColors[name] }))}
        value={accentColor(shown)}
        onChange={(hex) => {
          const known = ACCENTS.find(({ value }) => value === hex);
          choose(known?.name ?? hex);
        }}
        defaultOption={{
          label: t.appearance.theme,
          isSelected: shown === "default",
          onSelect: () => choose("default"),
        }}
        allowsCustom="swatch"
        isDisabled={isDisabled}
      />
      {refused.length ? (
        <Alert announce tone="warning" title={t.appearance.customRefused} onDismiss={() => setRefused([])}>
          {refused.join(" ")}
        </Alert>
      ) : null}
    </Stack>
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

/** Section de la fenêtre d’un thème ouvert, à la fin de la rubrique. */
export const THEME_WINDOW = "theme-window";

const percent = (value: number) => formatNumber(value, { style: "percent", maximumFractionDigits: 0 });

const SCHEME_ICONS: Record<string, ReactNode> = {
  light: <Sun aria-hidden="true" />,
  dark: <Moon aria-hidden="true" />,
  system: <MonitorCog aria-hidden="true" />,
};

/** Lignes d’exemple : elles montrent la taille du texte et l’écart des lignes. */
const SAMPLE = [
  { id: "1", title: "Claire Fournier", amount: 41_500 },
  { id: "2", title: "Atelier Vega", amount: 18_900 },
  { id: "3", title: "Nora Petit", amount: 27_300 },
];

/** Rubrique « Apparence » : mode, thème, accent, taille du texte, lignes, agents près de l’heure, durée des notifications, langue. */
export function useAppearanceSections(): SettingsSection[] {
  const t = useT();
  const appearance = useAppearance();
  const dark = useShell((state) => state.theme) === "dark";
  const locale = useAppearanceStore((state) => state.locale);
  const setLocale = useAppearanceStore((state) => state.setLocale);
  const textScale = useAppearanceStore((state) => state.textScale);
  const setTextScale = useAppearanceStore((state) => state.setTextScale);
  const agentsLayout = useAppearanceStore((state) => state.agentsLayout);
  const setAgentsLayout = useAppearanceStore((state) => state.setAgentsLayout);
  const keepMinutes = useAppearanceStore((state) => state.keepMinutes);
  const setKeepMinutes = useAppearanceStore((state) => state.setKeepMinutes);
  const themeName = useAppearanceStore((state) => state.themeName);
  const active = useAppearanceStore((state) => state.theme);
  const setThemeName = useAppearanceStore((state) => state.setThemeName);
  const userThemes = useAppearanceStore((state) => state.userThemes);
  const themesError = useAppearanceStore((state) => state.themesError);
  const reloadThemes = useAppearanceStore((state) => state.reloadThemes);
  const [editing, setEditing] = useState<Editing | null>(null);
  const names = socleMessages(locale);

  const ready = (name: string) => SOCLE_THEMES.some((theme) => theme.name === name);
  // Dossier des thèmes pas encore lu : le thème actif, déjà connu, se montre quand même.
  const own: { theme: SocleTheme; issues: string[] }[] = userThemes
    ? userThemes.flatMap(({ theme, issues }) => (theme ? [{ theme, issues }] : []))
    : active && !ready(active.name)
      ? [{ theme: active, issues: [] }]
      : [];
  const faulty = (userThemes ?? []).filter((entry) => entry.issues.length);
  const known = ready(themeName) || own.some(({ theme }) => theme.name === themeName);
  const startFrom = () => {
    const current =
      own.find(({ theme }) => theme.name === themeName)?.theme ??
      SOCLE_THEMES.find((theme) => theme.name === themeName);
    const theme = themeCopy(current ?? SOCLE_THEMES[0] ?? { name: BASE_THEME }, t.appearance.newThemeLabel);
    setEditing({ theme, original: null, issues: [] });
  };
  const scheme = dark ? "dark" : "light";
  const picture = (theme: SocleTheme) => ({
    id: theme.name,
    label: themeDisplayName(theme, names),
    visual: <ThemePreview scheme={scheme} theme={theme} size="sm" />,
  });

  return [
    {
      id: "appearance",
      settings: [
        {
          id: "theme",
          type: "choice",
          label: t.appearance.mode,
          hideLabel: true,
          display: "pictures",
          columns: 3,
          value: appearance.scheme,
          options: appearance.schemeOptions.map((option) => ({
            ...option,
            icon: SCHEME_ICONS[option.id],
            visual: (
              <ThemePreview
                scheme={option.id === "system" ? "auto" : option.id === "dark" ? "dark" : "light"}
                theme={active}
                accent={accentColor(appearance.accent)}
              />
            ),
          })),
          onChange: appearance.changeScheme,
        },
        {
          id: "socle-theme",
          type: "choice",
          label: t.appearance.theme,
          hideLabel: true,
          display: "pictures",
          columns: 7,
          value: known ? themeName : BASE_THEME,
          options: [
            ...SOCLE_THEMES.map(picture),
            ...own.map(({ theme, issues }) => ({
              ...picture(theme),
              action: {
                label: t.appearance.editorEdit(themeDisplayName(theme, names)),
                icon: <Pencil aria-hidden="true" />,
                onPress: () => setEditing({ theme, original: theme.name, issues }),
              },
            })),
          ],
          onChange: setThemeName,
          create: { label: t.appearance.create, onPress: startFrom },
        },
      ],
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
    // Un fichier de thème illisible, ou lu en partie, se dit avec sa raison.
    ...(faulty.length
      ? [
          {
            id: "faulty-themes",
            title: t.appearance.faultyThemes,
            settings: faulty.map(({ file, theme, issues }) => ({
              id: `file:${file}`,
              type: "item" as const,
              label: theme ? themeDisplayName(theme, names) : file,
              description: issues.join(" "),
              tags: [
                theme
                  ? { label: t.appearance.ignoredValues(issues.length), tone: "warning" as const }
                  : { label: t.appearance.unreadable, tone: "danger" as const },
              ],
            })),
          },
        ]
      : []),
    {
      id: "accent",
      content: <AccentRow accent={appearance.accent} isDisabled={!appearance.hasSpace} />,
    },
    {
      id: "text",
      width: "half",
      settings: [
        {
          id: "text-scale",
          type: "slider",
          label: t.appearance.textScale,
          hideLabel: true,
          value: textScale,
          minValue: TEXT_SCALE.min,
          maxValue: TEXT_SCALE.max,
          step: TEXT_SCALE.step,
          formatValue: percent,
          start: (
            <Text as="span" size="meta">
              A
            </Text>
          ),
          end: (
            <Text as="span" size="title">
              A
            </Text>
          ),
          onChange: setTextScale,
        },
        {
          id: "density",
          type: "choice",
          label: t.appearance.density,
          hideLabel: true,
          display: "segments",
          value: appearance.density,
          options: [
            { id: "desktop", label: t.appearance.densityCompact, icon: <Rows4 size={16} aria-hidden="true" /> },
            { id: "web", label: t.appearance.densityComfortable, icon: <Rows3 size={16} aria-hidden="true" /> },
          ],
          onChange: appearance.changeDensity,
        },
      ],
    },
    {
      id: "sample",
      width: "half",
      content: (
        <List
          label={t.appearance.sample}
          selectionMode="none"
          items={SAMPLE.map(({ id, title, amount }) => ({
            id,
            title,
            meta: formatNumber(amount, { style: "currency", currency: "EUR", maximumFractionDigits: 0 }),
          }))}
        />
      ),
    },
    {
      id: "agents-layout",
      settings: [
        {
          id: "agents-near-clock",
          type: "choice",
          label: t.appearance.agentsLayout,
          // Chez lui dans la barre des tâches (AP-126), les agents sont toujours en ligne.
          ...(soclePlatform() === "windows" ? { description: t.appearance.agentsLayoutTaskbar } : {}),
          display: "segments",
          value: agentsLayout,
          options: [
            { id: "line", label: t.appearance.agentsLine, icon: <Ellipsis size={16} aria-hidden="true" /> },
            { id: "arc", label: t.appearance.agentsArc, icon: <Rainbow size={16} aria-hidden="true" /> },
          ],
          onChange: (id: string) => setAgentsLayout(id === "arc" ? "arc" : "line"),
        },
        {
          id: "keep-notifications",
          type: "choice",
          label: t.appearance.keepNotifications,
          description: t.appearance.keepNotificationsHint,
          display: "segments",
          value: String(keepMinutes),
          options: KEEP_MINUTES.map((minutes) => ({ id: String(minutes), label: t.appearance.keepFor(minutes) })),
          onChange: (id: string) => setKeepMinutes(Number(id)),
        },
      ],
    },
    {
      id: "locale",
      settings: [
        {
          id: "language",
          type: "choice",
          label: t.appearance.language,
          hideLabel: true,
          display: "segments",
          value: locale,
          options: SOCLE_LOCALES.map((entry) => ({ id: entry.id, label: entry.label })),
          onChange: (id: string) => (isSocleLocale(id) ? setLocale(id) : undefined),
        },
      ],
    },
    // La fenêtre va dans sa propre section, à la fin : l’ouvrir ne change rien aux autres.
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
