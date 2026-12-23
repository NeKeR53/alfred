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

export function useTextEditorSection(): SettingsSection {
  const preferences = usePreferences();
  const savePreference = useAgentPreferences((state) => state.save);
  const preferencesStatus = useAgentPreferences((state) => state.status);
  // L’éditeur s’active d’abord ici ; il s’enregistre avec sa commande.
  const [editorWanted, setEditorWanted] = useState(false);
  const a = useT().agentSettings;
  const textEditor = preferences.textEditor?.command ?? "";
  const editorOn = Boolean(textEditor) || editorWanted;
  return {
    id: "text-editor",
    title: a.editor.title,
    hint: a.editor.description,
    settings: [
      {
        id: "enabled",
        type: "switch",
        label: a.editor.enable,
        value: editorOn,
        isDisabled: preferencesStatus === "loading",
        onChange: async (on) => {
          setEditorWanted(on);
          if (!on && textEditor) await savePreference("textEditor", null);
        },
      },
      ...(editorOn
        ? [
            {
              id: "command",
              type: "text",
              label: a.editor.command,
              description: a.editor.commandDescription(TEXT_EDITOR_DIRECTORY_PLACEHOLDER),
              value: textEditor,
              width: "lg",
              isDisabled: preferencesStatus === "loading",
              placeholder: `code --reuse-window "${TEXT_EDITOR_DIRECTORY_PLACEHOLDER}"`,
              validate: (value: string) => (value.trim() ? validateTextEditorCommand(value) : null),
              onChange: (value: string) =>
                savePreference("textEditor", value.trim() ? { command: value.trim() } : null),
            } satisfies Setting,
          ]
        : []),
    ],
  };
}
