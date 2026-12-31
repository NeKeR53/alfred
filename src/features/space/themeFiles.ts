/** Un thème copié, importé d’un fichier ou exporté. */
import { parseTheme, type SocleTheme, serializeTheme, socleMessages } from "socle-ui";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { slugify } from "../../lib/fold";
import { pickFiles, pickSaveFile } from "../../lib/native";
import { useAppearanceStore } from "../../shell/appearance";
import { notify } from "../../shell/notifications";
import { core } from "./core";

/** Thème de départ d’un nouveau thème : une copie du thème choisi, sous un autre nom. */
export function themeCopy(theme: SocleTheme, label: string): SocleTheme {
  return { ...structuredClone(theme), label, name: slugify(label) || "theme" };
}

/** Importe un thème : le fichier choisi est relu par `parseTheme`, puis ouvert dans l’éditeur avant d’être gardé. */
export async function importTheme(): Promise<{ theme: SocleTheme; issues: string[] } | null> {
  const t = messages();
  const [path] = await pickFiles(t.appearance.importDialog, { extensions: ["json"] });
  if (!path) return null;
  try {
    const text = await core.themesRead<string>({ path });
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
    await core.themesExport({ destination, content: serializeTheme(theme) });
    notify({ title: t.appearance.exported, description: destination, tone: "success" });
  } catch (failure) {
    notify({ title: t.appearance.notExported, description: errorMessage(failure), tone: "error" });
  }
}
