/**
 * Fenêtre « Créer / modifier un thème » : `ThemeEditor` de socle-ui dans une `Modal` `xl`. La barre d’outils importe,
 * exporte, duplique ou supprime ; le pied enregistre. Un thème n’est enregistré que si ses contrastes passent
 * (`isThemeSavable`) et si son nom n’est pas celui d’un thème prêt. L’aperçu ne touche jamais au reste de l’app.
 */

import { Copy, Download, FolderOpen, Trash2, Upload } from "lucide-react";
import { useState } from "react";
import {
  ActionBar,
  Alert,
  Button,
  isThemeSavable,
  Modal,
  SOCLE_THEMES,
  type SocleTheme,
  Stack,
  socleMessages,
  ThemeEditor,
  themeDisplayName,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { useAppearanceStore } from "../../shell/appearance";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { exportTheme, importTheme, themeCopy } from "./AppearanceSettings";
import { core } from "./core";

const icon = (Icon: typeof Copy) => <Icon size={16} aria-hidden="true" />;

export function ThemeEditorModal({
  initial,
  original,
  importIssues,
  onClose,
}: {
  initial: SocleTheme;
  /** Nom du thème de l’utilisateur ouvert ; `null` pour un nouveau thème (créé, dupliqué ou importé). */
  original: string | null;
  importIssues: string[];
  onClose: () => void;
}) {
  const t = useT();
  // Mode réel de l’app (le système déjà résolu) : l’aperçu part du mode affiché.
  const shellTheme = useShell((state) => state.theme);
  const userThemes = useAppearanceStore((state) => state.userThemes);
  const names = socleMessages(useAppearanceStore((state) => state.locale));
  const saveTheme = useAppearanceStore((state) => state.saveTheme);
  const deleteTheme = useAppearanceStore((state) => state.deleteTheme);
  const folder = useAppearanceStore((state) => state.themesFolder);
  const setThemeName = useAppearanceStore((state) => state.setThemeName);
  const [value, setValue] = useState(initial);
  const [saved, setSaved] = useState(original);
  const [issues, setIssues] = useState(importIssues);
  const [busy, setBusy] = useState(false);

  const ready = SOCLE_THEMES.some((theme) => theme.name === value.name);
  const replaces =
    !ready && value.name !== saved && (userThemes ?? []).some((entry) => entry.theme?.name === value.name);
  const savable = !ready && Boolean(value.name) && isThemeSavable(value);
  const startMode = shellTheme === "dark" ? "dark" : "light";

  const save = async (use: boolean) => {
    setBusy(true);
    const attempt = async () => {
      await saveTheme(value);
      // Renommé : l’ancien fichier part, le nouveau le remplace.
      if (saved && saved !== value.name) await deleteTheme(saved);
      if (use) await setThemeName(value.name);
      notify({ title: t.appearance.saved, description: themeDisplayName(value, names), tone: "success" });
      onClose();
    };
    await attempt().catch((failure) => {
      notify({
        title: t.appearance.notSavedTitle,
        description: errorMessage(failure),
        tone: "error",
      });
    });
    setBusy(false);
  };

  const actions = [
    {
      id: "import",
      label: t.appearance.importTheme,
      icon: icon(Upload),
      onPress: async () => {
        const result = await importTheme();
        if (!result) return;
        setValue(result.theme);
        setIssues(result.issues);
        setSaved(null);
      },
    },
    { id: "export", label: t.appearance.export, icon: icon(Download), onPress: () => exportTheme(value) },
    {
      id: "duplicate",
      label: t.appearance.duplicate,
      icon: icon(Copy),
      onPress: () => {
        setValue(themeCopy(value, t.appearance.copyOf(themeDisplayName(value, names))));
        setSaved(null);
      },
    },
    {
      id: "folder",
      label: t.appearance.openFolder,
      icon: icon(FolderOpen),
      isHidden: !folder,
      onPress: async () => {
        await core
          .filesReveal({ path: folder })
          .catch((failure: unknown) =>
            notify({ title: t.appearance.folderNotShown, description: errorMessage(failure), tone: "error" }),
          );
      },
    },
    {
      id: "delete",
      label: t.appearance.delete,
      icon: icon(Trash2),
      danger: true,
      isHidden: !saved,
      confirm: {
        title: t.appearance.deleteTitle(themeDisplayName(value, names)),
        message: t.appearance.deleteMessage,
        confirmLabel: t.appearance.delete,
      },
      onPress: async () => {
        if (!saved) return;
        try {
          await deleteTheme(saved);
          notify({ title: t.appearance.deleted, description: themeDisplayName(value, names), tone: "success" });
          onClose();
        } catch (failure) {
          notify({
            title: t.appearance.notDeleted,
            description: errorMessage(failure),
            tone: "error",
          });
        }
      },
    },
  ];

  return (
    <Modal
      isOpen
      onOpenChange={(open) => (open ? undefined : onClose())}
      size="xl"
      bodyPadding="standard"
      title={saved ? t.appearance.editorEdit(themeDisplayName(value, names)) : t.appearance.editorNew}
      description={t.appearance.editorDescription}
      isBusy={busy}
      toolbar={<ActionBar actions={actions} zone="toolbar" subject={themeDisplayName(value, names)} />}
      footer={
        <>
          <Button variant="secondary" onPress={onClose}>
            {t.common.cancel}
          </Button>
          <Button variant="secondary" isDisabled={!savable} onPress={() => void save(false)}>
            {t.appearance.save}
          </Button>
          <Button variant="primary" isPending={busy} isDisabled={!savable} onPress={() => void save(true)}>
            {t.appearance.saveAndUse}
          </Button>
        </>
      }
    >
      <Stack gap={12}>
        {issues.length ? (
          <Alert tone="warning" title={t.appearance.importIssues} onDismiss={() => setIssues([])}>
            {issues.join(" ")}
          </Alert>
        ) : null}
        {ready ? (
          <Alert announce tone="warning">
            {t.appearance.nameTaken}
          </Alert>
        ) : replaces ? (
          <Alert announce tone="info">
            {t.appearance.replaces}
          </Alert>
        ) : null}
        <ThemeEditor value={value} onChange={setValue} defaultPreviewMode={startMode} />
      </Stack>
    </Modal>
  );
}
