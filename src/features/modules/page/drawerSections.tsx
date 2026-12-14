/**
 * Des sections de réglages (`SettingsSection`) en sections du panneau de détail (`DetailSection`, recette « Liste et
 * fiche ») : la création d’un module se lit dans le panneau, à côté de la liste. Une ligne d’information devient un
 * champ ; un menu (`select`, `selects`) devient un champ avec son menu de choix à droite ; un interrupteur, un champ à
 * interrupteur ; les éléments (`item`) forment une courte liste, avec leur état et leurs actions (une icône, puis
 * « … »). La phrase de la section passe en tête de son contenu, le contenu libre après la liste.
 */
import { MoreHorizontal, SlidersHorizontal } from "lucide-react";
import type { ReactNode } from "react";
import {
  type Action,
  arrangeActions,
  type DetailField,
  type DetailSection,
  DropdownMenu,
  type ListItemData,
  type Setting,
  type SettingsSection,
  type TableRowAction,
  useConfirm,
} from "socle-ui";
import { useT } from "../../../i18n";
import { Stack, Text } from "../../../kit";
import { notify } from "../../../shell/notifications";
import { errorMessage } from "../api";
import { shortList } from "./InstalledTab";

const icon = { size: 16, "aria-hidden": true } as const;

interface Option {
  id: string;
  label: string;
  isDisabled?: boolean;
}
type Options = ReadonlyArray<Option | { title?: string; options: Option[] }>;

const flat = (options: Options): Option[] =>
  options.flatMap((option) => ("options" in option ? option.options : [option]));

/** Un menu de choix en champ : la valeur choisie, et le menu à droite (une seule coche). */
function choiceField(
  id: string,
  label: string,
  value: string | null,
  options: Options,
  onChange: (id: string) => unknown,
  failed: (error: unknown) => void,
  isDisabled: boolean | undefined,
): DetailField {
  const chosen = flat(options).find((option) => option.id === value)?.label ?? "";
  const choose = (keys: Iterable<unknown>) => {
    const [key] = [...keys];
    if (typeof key === "string" && key !== value) Promise.resolve(onChange(key)).catch(failed);
  };
  const section = (title: string | undefined, items: Option[], key: string) => (
    <DropdownMenu.Section
      key={key}
      title={title}
      selectionMode="single"
      selectedKeys={value ? [value] : []}
      onSelectionChange={choose}
    >
      {items.map((option) => (
        <DropdownMenu.Item key={option.id} id={option.id} label={option.label} isDisabled={option.isDisabled} />
      ))}
    </DropdownMenu.Section>
  );
  const grouped = options.some((option) => "options" in option);
  return {
    id,
    label,
    value: chosen,
    ...(isDisabled
      ? {}
      : {
          action: {
            type: "icon" as const,
            icon: <SlidersHorizontal {...icon} />,
            label,
            menu: grouped
              ? options.map((group, index) =>
                  "options" in group ? section(group.title, group.options, `group-${index}`) : null,
                )
              : section(label, flat(options), "options"),
          },
        }),
  };
}

/** Lance une action de ligne : confirmation d’abord si elle en demande une, copie pour une action « copier ». */
function useRunAction(): (action: Action) => void {
  const confirm = useConfirm();
  const failed = (action: Action) => (error: unknown) =>
    notify({ title: action.label, description: errorMessage(error), tone: "error" });
  return (action) => {
    if (action.isDisabled) return;
    if (action.kind === "copy" && action.copyValue !== undefined) {
      const value = action.copyValue;
      void Promise.resolve(typeof value === "function" ? value() : value)
        .then((text) => navigator.clipboard.writeText(text))
        .catch(failed(action));
      return;
    }
    const press = () => Promise.resolve(action.onPress?.()).then(() => undefined);
    if (action.confirm) {
      const asked = typeof action.confirm === "string" ? { title: action.confirm } : action.confirm;
      void confirm({
        title: asked.title,
        ...("message" in asked && asked.message ? { message: asked.message } : {}),
        confirmLabel: ("confirmLabel" in asked && asked.confirmLabel) || action.label,
        tone: action.danger ? "danger" : "default",
        onConfirm: press,
      });
      return;
    }
    void press().catch(failed(action));
  };
}

/** Les actions d’un élément, règle de la zone `row` : une icône, puis le reste dans « … », le destructeur en dernier. */
function rowActions(actions: Action[], label: string, run: (action: Action) => void): TableRowAction[] {
  const shown = actions.filter((action) => !action.isHidden);
  const direct = arrangeActions(shown, "row")
    .icons.filter((action) => action.icon && !action.isDisabled)
    .slice(0, 1);
  const rest = shown.filter((action) => !direct.includes(action));
  const safe = rest.filter((action) => !action.danger);
  const risky = rest.filter((action) => action.danger);
  const item = (action: Action) => (
    <DropdownMenu.Item
      key={action.id}
      label={action.label}
      danger={action.danger}
      isDisabled={action.isDisabled}
      {...(action.disabledReason ? { disabledReason: action.disabledReason } : {})}
      onAction={() => run(action)}
    />
  );
  return [
    ...direct.map((action) => ({ icon: action.icon, label: action.label, onPress: () => run(action) })),
    ...(rest.length > 0
      ? [
          {
            icon: <MoreHorizontal {...icon} />,
            label,
            menu: (
              <>
                {safe.map(item)}
                {risky.length > 0 && safe.length > 0 ? <DropdownMenu.Separator /> : null}
                {risky.map(item)}
              </>
            ),
          },
        ]
      : []),
  ];
}

/** Une section de réglages en section du panneau ; `title` quand elle n’en a pas. */
function toDetailSection(
  section: SettingsSection,
  title: string,
  run: (action: Action) => void,
  failed: (error: unknown) => void,
  actionsOf: (name: string) => string,
): DetailSection {
  const fields: DetailField[] = [];
  const items: Array<{ item: ListItemData; actions: Action[] }> = [];
  for (const setting of section.settings ?? ([] as Setting[])) {
    if (setting.type === "info") fields.push({ id: setting.id, label: setting.label, value: setting.value });
    else if (setting.type === "select")
      fields.push(
        choiceField(
          setting.id,
          setting.label,
          setting.value,
          setting.options,
          setting.onChange,
          failed,
          setting.isDisabled,
        ),
      );
    else if (setting.type === "selects")
      for (const part of setting.selects)
        fields.push(
          choiceField(
            `${setting.id}:${part.id}`,
            part.label,
            part.value,
            part.options,
            part.onChange,
            failed,
            setting.isDisabled,
          ),
        );
    else if (setting.type === "switch")
      fields.push({
        id: setting.id,
        label: setting.label,
        value: setting.description ?? "",
        ...(setting.isDisabled
          ? {}
          : {
              action: {
                type: "switch" as const,
                isSelected: setting.value,
                onChange: (next: boolean) => void Promise.resolve(setting.onChange(next)).catch(failed),
              },
            }),
      });
    else if (setting.type === "item") {
      // Une seule étiquette : l’état de la ligne. Plusieurs : celle qui demande l’attention reste une étiquette, les
      // mots neutres (provenance, langage) passent en tête du sous-titre.
      const tags = setting.tags ?? [];
      const tag =
        tags.length === 1 ? tags[0] : tags.find((candidate) => candidate.tone && candidate.tone !== "neutral");
      const subtitle = [
        ...tags.filter((candidate) => candidate !== tag).map((candidate) => candidate.label),
        setting.description,
      ]
        .filter(Boolean)
        .join(" · ");
      items.push({
        item: {
          id: setting.id,
          title: setting.label,
          ...(subtitle ? { subtitle } : setting.code ? { subtitle: setting.code } : {}),
          ...(subtitle && setting.code ? { meta: setting.code } : {}),
          ...(tag ? { status: { label: tag.label, tone: tag.tone ?? "neutral" } } : {}),
        },
        actions: setting.actions ?? [],
      });
    } else if (setting.type === "action")
      fields.push({
        id: setting.id,
        label: setting.label,
        value: setting.description ?? "",
        action: { type: "link", label: setting.action.label, onPress: () => run(setting.action) },
      });
  }
  const list = shortList(
    title,
    items.map((entry) => entry.item),
    items.some((entry) => entry.actions.length > 0)
      ? (item) => {
          const entry = items.find((candidate) => candidate.item.id === item.id);
          return entry ? rowActions(entry.actions, actionsOf(item.title), run) : [];
        }
      : undefined,
  );
  const content: ReactNode =
    section.description || (list && section.content) ? (
      <Stack gap="sm">
        {section.description ? (
          <Text size="meta" tone="muted">
            {section.description}
          </Text>
        ) : null}
        {list}
        {section.content}
      </Stack>
    ) : (
      (list ?? section.content)
    );
  return {
    id: section.id,
    title: section.title ?? title,
    ...(fields.length ? { fields } : {}),
    ...(content ? { content } : {}),
    ...(section.emptyMessage ? { empty: section.emptyMessage } : {}),
    ...(section.actions?.length ? { actions: section.actions } : {}),
  };
}

/** Les sections du panneau, depuis des sections de réglages, chacune avec son titre de repli. */
export function useDetailSections(): (sections: Array<{ section: SettingsSection; title: string }>) => DetailSection[] {
  const run = useRunAction();
  const actionsOf = useT().modules.creation.rowActions;
  const failed = (error: unknown) => notify({ title: errorMessage(error), tone: "error" });
  return (sections) => sections.map(({ section, title }) => toDetailSection(section, title, run, failed, actionsOf));
}
