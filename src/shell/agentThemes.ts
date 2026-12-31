/**
 * Thèmes pour l’agent (`alfred theme list|read|check|save|use`) : le cœur pose la
 * question à l’interface (`agent:theme`), qui seule sait lire et vérifier un thème (`parseTheme`, contrastes de
 * socle-ui). Un thème passe par les mêmes règles que l’éditeur et l’import, plus deux exigences pour l’agent : les deux
 * modes complets, et chaque texte lisible sur chaque fond. Activer un thème passe par le store de l’apparence : l’écran
 * change tout de suite, les autres fenêtres suivent.
 *
 * Les textes rendus vont à l’agent : ils restent en français (docs/langues-et-themes.md).
 */
import {
  accentIssues,
  findSocleTheme,
  parseTheme,
  SOCLE_THEMES,
  type SocleTheme,
  serializeTheme,
  socleMessages,
  TEXT_SCALE,
  themeDisplayName,
  themeEditorIssues,
} from "socle-ui";
import { errorMessage } from "../lib/errors";
import { accentColor } from "../runtime/accent";
import { contrastRatio, type Rgba } from "../runtime/reviewPage";
import { BASE_THEME, resolveTheme, useAppearanceStore } from "./appearance";
import { spaceCore } from "./core/space";
import { useShell } from "./store";

/** Tokens que chaque mode d’un thème de l’agent donne, comme un thème prêt (doc de socle-ui, « Ajouter un thème prêt »). */
const REQUIRED_TOKENS = [
  "surface",
  "surface-side",
  "surface-raised",
  "field",
  "hover",
  "selected",
  "line",
  "line-strong",
  "fg",
  "fg-2",
  "fg-3",
  "accent",
  "accent-fg",
  "accent-text",
  "info",
] as const;

/** Textes et fonds où ils se posent : chaque paire atteint AA (4,5:1). */
const TEXT_PAIRS: ReadonlyArray<readonly [string, string]> = [
  ["fg", "surface"],
  ["fg", "surface-side"],
  ["fg", "surface-raised"],
  ["fg", "field"],
  ["fg-2", "surface"],
  ["fg-2", "surface-side"],
  ["fg-2", "surface-raised"],
  ["fg-3", "surface"],
  ["fg-3", "surface-raised"],
  ["accent-text", "surface"],
  ["accent-text", "surface-raised"],
  ["accent-fg", "accent"],
];
const AA = 4.5;
const NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;
const HEX6 = /^#[0-9a-f]{6}$/i;

function rgb(hex: string): Rgba {
  return {
    r: Number.parseInt(hex.slice(1, 3), 16),
    g: Number.parseInt(hex.slice(3, 5), 16),
    b: Number.parseInt(hex.slice(5, 7), 16),
    a: 1,
  };
}

const MODE_LABEL = { light: "clair", dark: "sombre" } as const;

/** Résultat de la vérification d’un thème : le thème lu, et tout ce qui empêche de l’enregistrer. */
export interface ThemeCheck {
  theme: SocleTheme | null;
  issues: string[];
}

/**
 * Vérifie un thème proposé par l’agent (objet ou texte JSON) : valeurs sûres (`parseTheme`), nom de fichier, libellé,
 * clair et sombre complets en hexadécimal, contrastes de l’éditeur (`themeEditorIssues`) et de chaque texte.
 */
export function checkTheme(input: unknown): ThemeCheck {
  let value = input;
  if (typeof input === "string") {
    try {
      value = JSON.parse(input);
    } catch (error) {
      return { theme: null, issues: [`JSON illisible : ${errorMessage(error)}`] };
    }
  }
  const parsed = parseTheme(value);
  const issues = [...parsed.issues];
  const theme = parsed.theme;
  if (!theme) return { theme: null, issues: issues.length ? issues : ["Ce n’est pas un thème (objet avec `name`)."] };

  if (!NAME.test(theme.name)) {
    issues.push(
      `name « ${theme.name} » : minuscules sans accent, chiffres et tirets seulement, 64 caractères au plus (ex. « bleu-nuit »).`,
    );
  }
  if (findSocleTheme(theme.name)) {
    issues.push(`name « ${theme.name} » : c’est le nom d’un thème prêt. Choisis un autre nom.`);
  }
  if (!theme.label?.trim()) issues.push("label manquant : le nom montré à l’utilisateur (ex. « Bleu nuit »).");

  for (const mode of ["light", "dark"] as const) {
    const tokens: Record<string, string | undefined> = theme[mode] ?? {};
    const missing = REQUIRED_TOKENS.filter((token) => !tokens[token]);
    if (missing.length) issues.push(`${mode} (mode ${MODE_LABEL[mode]}) : il manque ${missing.join(", ")}.`);
    const notHex = REQUIRED_TOKENS.filter((token) => tokens[token] && !HEX6.test(tokens[token] ?? ""));
    if (notHex.length) {
      issues.push(
        `${mode} : ${notHex.join(", ")} en hexadécimal à 6 chiffres (dièse et six chiffres), pour vérifier les contrastes.`,
      );
    }
    for (const [text, background] of TEXT_PAIRS) {
      const fg = tokens[text];
      const bg = tokens[background];
      if (!fg || !bg || !HEX6.test(fg) || !HEX6.test(bg)) continue;
      const ratio = contrastRatio(rgb(fg), rgb(bg));
      if (ratio < AA) {
        issues.push(
          `${mode} : ${text} (${fg}) sur ${background} (${bg}) donne ${ratio.toFixed(2)}:1, il faut ${AA}:1. ` +
            (mode === "light"
              ? `Fonce ${text} ou éclaircis ${background}.`
              : `Éclaircis ${text} ou fonce ${background}.`),
        );
      }
    }
  }
  for (const issue of themeEditorIssues(theme)) issues.push(`Contraste : ${issue}`);
  return { theme, issues: [...new Set(issues)] };
}

interface ThemeRequest {
  action: "list" | "read" | "check" | "save" | "use";
  name?: string;
  theme?: unknown;
  replace?: boolean;
  use?: boolean;
  textScale?: number;
  accent?: string;
}

function described(theme: SocleTheme) {
  return { name: theme.name, label: themeDisplayName(theme, socleMessages(useAppearanceStore.getState().locale)) };
}

async function loadedThemes() {
  const store = useAppearanceStore.getState();
  if (store.userThemes === undefined) await store.reloadThemes();
  return useAppearanceStore.getState();
}

function list() {
  const state = useAppearanceStore.getState();
  const shell = useShell.getState();
  return {
    active: state.themeName,
    mode: shell.themeFollowsSystem ? "system" : shell.theme,
    textScale: state.textScale,
    spaceAccent: shell.snapshot?.accent ?? null,
    folder: state.themesFolder,
    ready: SOCLE_THEMES.map((theme) => ({ ...described(theme), base: theme.name === BASE_THEME })),
    user: (state.userThemes ?? []).map((entry) => ({
      file: entry.file,
      ...(entry.theme ? described(entry.theme) : { name: null, label: null }),
      ...(entry.issues.length ? { issues: entry.issues } : {}),
    })),
    ...(state.themesError ? { error: state.themesError } : {}),
  };
}

function refused(issues: string[]): Error {
  return new Error(
    `Thème refusé, rien n’est enregistré. Corrige puis relance :\n${issues.map((issue) => `- ${issue}`).join("\n")}`,
  );
}

/** Accent de l’espace demandé : `null` pour celui du thème, sinon un nom d’accent ou une couleur lisible. */
function chosenAccent(value: string): string | null {
  if (value === "default") return null;
  const color = accentColor(value);
  if (!color) throw new Error(`accent « ${value} » : « default », un nom d’accent (blue, teal…) ou #rrggbb.`);
  const issues = accentIssues(color);
  if (issues.length) throw new Error(`accent « ${value} » refusé : ${issues.join(" ; ")}`);
  return value;
}

async function use(name: string, request: ThemeRequest) {
  const state = await loadedThemes();
  if (name !== BASE_THEME && !resolveTheme(name, state.userThemes)) {
    throw new Error(`Thème « ${name} » introuvable. \`alfred theme list\` donne la liste.`);
  }
  // Tout est vérifié avant de changer quoi que ce soit : un refus laisse l’apparence telle qu’elle était.
  const { textScale } = request;
  if (textScale !== undefined && (typeof textScale !== "number" || Number.isNaN(textScale))) {
    throw new Error(`textScale : un nombre de ${TEXT_SCALE.min} à ${TEXT_SCALE.max}.`);
  }
  const accent = request.accent === undefined ? undefined : chosenAccent(request.accent);
  const previous = state.themeName;
  await state.setThemeName(name);
  if (textScale !== undefined) await state.setTextScale(textScale);
  if (accent !== undefined) {
    await spaceCore.spaceUpdateLayout({
      accent,
      message: accent ? `Couleur d’accent : ${accent}` : "Couleur d’accent par défaut",
    });
    await useShell.getState().refresh();
  }
  const after = useAppearanceStore.getState();
  const spaceAccent = useShell.getState().snapshot?.accent ?? null;
  return {
    active: name,
    previous,
    textScale: after.textScale,
    spaceAccent,
    ...(spaceAccent
      ? {
          note: `L’espace a sa propre couleur d’accent (${spaceAccent}) : elle passe avant celle du thème. Pour prendre l’accent du thème : \`alfred theme use ${name} --accent default\`.`,
        }
      : {}),
    undo: `alfred theme use ${previous}`,
  };
}

/** Réponse à une demande `agent:theme` du cœur. */
export async function answerThemeRequest(request: ThemeRequest): Promise<unknown> {
  switch (request.action) {
    case "list":
      await loadedThemes();
      return list();
    case "read": {
      const state = await loadedThemes();
      const name = request.name ?? state.themeName;
      const theme = resolveTheme(name, state.userThemes);
      if (!theme) throw new Error(`Thème « ${name} » introuvable. \`alfred theme list\` donne la liste.`);
      return { ready: Boolean(findSocleTheme(name)), theme: JSON.parse(serializeTheme(theme)) };
    }
    case "check": {
      const { theme, issues } = checkTheme(request.theme);
      return issues.length
        ? { ok: false, issues }
        : { ok: true, name: theme?.name, next: `alfred theme save --json '{"theme": …, "use": true}'` };
    }
    case "save": {
      const { theme, issues } = checkTheme(request.theme);
      if (!theme || issues.length) throw refused(issues);
      const state = await loadedThemes();
      const exists = (state.userThemes ?? []).some((entry) => entry.theme?.name === theme.name);
      if (exists && !request.replace) {
        throw new Error(
          `Un thème « ${theme.name} » existe déjà. Pour le remplacer : \`replace: true\` ; sinon, un autre name.`,
        );
      }
      await state.saveTheme(theme);
      const saved = {
        saved: theme.name,
        file: `${theme.name}.json`,
        folder: useAppearanceStore.getState().themesFolder,
      };
      if (!request.use) return { ...saved, next: `alfred theme use ${theme.name}` };
      return { ...saved, ...(await use(theme.name, request)) };
    }
    case "use": {
      if (!request.name) throw new Error("name : le thème à activer (`alfred theme list` donne la liste).");
      return use(request.name, request);
    }
    default:
      throw new Error(`Action inconnue : ${String((request as { action?: unknown }).action)}`);
  }
}
