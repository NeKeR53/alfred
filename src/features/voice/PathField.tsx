import { Eraser, FileSearch, Pencil } from "lucide-react";
import type { ItemSetting, OpenFormFunction } from "socle-ui";
import { messages } from "../../i18n";
import { inTauri, pickFile } from "../../lib/native";

/**
 * Ligne de réglage d’un chemin de fichier : le chemin en description, « Modifier le chemin… » (saisie libre),
 * « Choisir un fichier… » dans l’application, et « Effacer » quand la valeur peut rester vide.
 */
export function pathSetting({
  id,
  label,
  description,
  value,
  placeholder,
  clearable = true,
  openForm,
  onCommit,
}: {
  id: string;
  label: string;
  description: string;
  value: string;
  placeholder?: string;
  clearable?: boolean;
  openForm: OpenFormFunction;
  onCommit: (value: string) => unknown;
}): ItemSetting {
  const t = messages().voice.path;
  return {
    id,
    type: "item",
    label,
    description: value ? `${description} ${value}` : `${description}${placeholder ? t.empty(placeholder) : ""}`,
    actions: [
      {
        id: "edit",
        label: t.edit(label),
        icon: <Pencil size={16} aria-hidden="true" />,
        onPress: async () => {
          const values = await openForm({
            title: label,
            submitLabel: t.save,
            initialValues: { path: value },
            fields: [{ name: "path", label: t.path, placeholder, autoComplete: "off" }],
          });
          const next = String(values?.path ?? "").trim();
          if (values && next !== value) await onCommit(next);
        },
      },
      {
        id: "pick",
        label: t.pick(label),
        icon: <FileSearch size={16} aria-hidden="true" />,
        isHidden: !inTauri,
        onPress: async () => {
          const picked = await pickFile(label);
          if (picked) await onCommit(picked);
        },
      },
      {
        id: "clear",
        label: t.clear(label),
        icon: <Eraser size={16} aria-hidden="true" />,
        isHidden: !clearable || !value,
        onPress: () => onCommit(""),
      },
    ],
  };
}
