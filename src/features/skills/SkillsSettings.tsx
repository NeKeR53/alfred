/**
 * Section « Skills » de Réglages → Agent : les skills de l’espace (un interrupteur par ligne), puis ceux
 * que les harnais trouvent déjà sur le poste, avec leur origine et « Importer ». Une ligne par skill : la description
 * suit le nom sur la même ligne et se coupe (texte entier au survol). La fiche complète est dans Plugins → Skills.
 *
 * Chemin de chargement : la page s’affiche tout de suite, les deux sections en squelettes tant que `skills.list` n’a
 * pas répondu (une lecture du disque du poste) ; une relecture garde la liste affichée ; une panne s’affiche à la
 * place de la liste, jamais comme une liste vide.
 */
import { Download, ExternalLink, FolderInput } from "lucide-react";
import { useEffect } from "react";
import { Badge, type SettingsSection, Table } from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { openModules } from "../modules/page/open";
import {
  chooseAndImportSkill,
  importLocalSkill,
  localRows,
  openSkill,
  SKILL_STATUS,
  type SkillRow,
  spaceRows,
  toggleSkill,
} from "./model";
import { startSkills, useSkills } from "./store";

const icon = { size: 16, "aria-hidden": true } as const;

// Toutes les colonnes se règlent, la première comprise : une autre colonne prend la place restante (Table, D-530).
const columnsOf = (t: AlfredMessages["skills"]) => [
  { id: "name", label: t.columns.name, width: 480 },
  { id: "active", label: t.columns.active, width: 90, grow: true },
];
const localColumnsOf = (t: AlfredMessages["skills"]) => [
  { id: "name", label: t.columns.name, width: 320 },
  { id: "origin", label: t.columns.origin, width: 220, grow: true },
  { id: "status", label: t.columns.status, width: 140 },
];

function cell(row: SkillRow, column: string) {
  if (column === "status") {
    const status = SKILL_STATUS[row.status];
    return <Badge tone={status.tone}>{status.label}</Badge>;
  }
  return String(row[column] ?? "");
}

const description = (row: SkillRow) => row.description || undefined;

/** Interrupteur de la colonne « Actif » : effet immédiat, retour et notification si le cœur refuse. */
const activeSwitch = (t: AlfredMessages["skills"]) => (row: SkillRow, column: string) =>
  column === "active"
    ? {
        label: t.activate(row.name),
        isSelected: row.active,
        onChange: (next: boolean) => toggleSkill(row.skill, next),
      }
    : undefined;

export function useSkillsSections(): SettingsSection[] {
  const list = useSkills((state) => state.list);
  const failure = useSkills((state) => state.failure);
  const t = useT().skills;

  useEffect(() => startSkills(), []);

  const space = list ? spaceRows(list) : [];
  const local = list ? localRows(list) : [];
  const failed = failure !== undefined && list === undefined;

  return [
    {
      id: "skills",
      title: t.title,
      description: t.description,
      isLoading: list === undefined && !failed,
      actions: [
        {
          id: "import",
          label: t.importSkill,
          icon: <FolderInput {...icon} />,
          onPress: () => chooseAndImportSkill(),
        },
        {
          id: "plugins",
          label: t.openInPlugins,
          icon: <ExternalLink {...icon} />,
          onPress: () => openModules({ tab: "skills" }),
        },
      ],
      emptyMessage: failed ? t.unreadable(failure) : t.emptySpace,
      // Les tableaux touchent les bords de la rubrique (D-668).
      joined: true,
      content: space.length ? (
        <Table<SkillRow>
          label={t.spaceTable}
          columns={columnsOf(t)}
          rows={space}
          selectionMode="none"
          renderCell={cell}
          rowDescription={description}
          onAction={(id) => openSkill(String(id).replace(/^space:/, ""))}
          cellSwitch={activeSwitch(t)}
        />
      ) : undefined,
    },
    {
      id: "local-skills",
      title: t.localTitle,
      description: t.localDescription,
      isLoading: list === undefined && !failed,
      emptyMessage: failed ? t.localUnreadable : t.localEmpty,
      joined: true,
      content: local.length ? (
        <Table<SkillRow>
          label={t.localTitle}
          columns={localColumnsOf(t)}
          rows={local}
          selectionMode="none"
          renderCell={cell}
          rowDescription={description}
          rowActions={(row) =>
            row.skill.inSpace
              ? []
              : [
                  {
                    icon: <Download {...icon} />,
                    label: t.import,
                    onPress: () => void importLocalSkill(row.skill),
                  },
                ]
          }
        />
      ) : undefined,
    },
  ];
}
