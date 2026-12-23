/** Section « Éditeur de texte » de Réglages › Atelier : la commande qui ouvre le dossier d’une conversation. */
import { useState } from "react";
import type { Setting, SettingsSection } from "socle-ui";
import { messages, useT } from "../../i18n";
import { useAgentPreferences, usePreferences } from "../agent/panel/agentPreferences";

const TEXT_EDITOR_DIRECTORY_PLACEHOLDER = "{{directory}}";

/** Erreur de la commande de l’éditeur, repris de `validateTextEditorCommand` de OneApp. */
export function validateTextEditorCommand(command: string): string | undefined {
  const value = command.trim();
  const t = messages().agentSettings.editor;
  if (!value) return t.missingCommand;
  if (!value.includes(TEXT_EDITOR_DIRECTORY_PLACEHOLDER))
    return t.missingPlaceholder(TEXT_EDITOR_DIRECTORY_PLACEHOLDER);
  let quoted = false;
  for (const character of value) if (character === '"') quoted = !quoted;
  if (quoted) return t.unclosedQuote;
  return undefined;
}

/** Les deux éditeurs proposés ; tout autre s’écrit en commande. */
const EDITORS: Record<"code" | "zed", { label: string; command: string }> = {
  code: { label: "VS Code", command: `code --reuse-window "${TEXT_EDITOR_DIRECTORY_PLACEHOLDER}"` },
  zed: { label: "Zed", command: `zed "${TEXT_EDITOR_DIRECTORY_PLACEHOLDER}"` },
};
const OTHER = "other";

/** Une commande vide retire l’éditeur : le bouton « Ouvrir dans l’éditeur » de la page Agent s’éteint. */
export function useTextEditorSection(): SettingsSection {
  const preferences = usePreferences();
  const savePreference = useAgentPreferences((state) => state.save);
  const isDisabled = useAgentPreferences((state) => state.status) === "loading";
  // « Une commande » s’ouvre d’abord ici ; elle s’enregistre une fois écrite.
  const [isWriting, setWriting] = useState(false);
  const e = useT().agentSettings.editor;
  const command = preferences.textEditor?.command ?? "";
  const known = (["code", "zed"] as const).find((id) => EDITORS[id].command === command);
  const value = isWriting ? OTHER : (known ?? (command ? OTHER : null));
  const settings: Setting[] = [
    {
      id: "editor",
      type: "choice",
      display: "segments",
      label: e.title,
      value,
      isDisabled,
      options: [
        { id: "code", label: EDITORS.code.label },
        { id: "zed", label: EDITORS.zed.label },
        { id: OTHER, label: e.command },
      ],
      onChange: async (next) => {
        setWriting(next === OTHER);
        if (next === "code" || next === "zed") await savePreference("textEditor", { command: EDITORS[next].command });
      },
    },
  ];
  if (value === OTHER)
    settings.push({
      id: "command",
      type: "text",
      label: e.command,
      value: command,
      width: "lg",
      isDisabled,
      placeholder: `subl "${TEXT_EDITOR_DIRECTORY_PLACEHOLDER}"`,
      validate: (text) => (text.trim() ? validateTextEditorCommand(text) : null),
      onChange: (text) => savePreference("textEditor", text.trim() ? { command: text.trim() } : null),
    });
  return { id: "text-editor", settings };
}
