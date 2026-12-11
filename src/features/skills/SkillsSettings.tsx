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

const COLUMNS = [
  { id: "name", label: "Nom" },
  { id: "active", label: "Actif", width: 90 },
];
const LOCAL_COLUMNS = [
  { id: "name", label: "Nom" },
  { id: "origin", label: "Origine", width: 220 },
  { id: "status", label: "État", width: 140 },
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
const activeSwitch = (row: SkillRow, column: string) =>
  column === "active"
    ? {
        label: `Activer ${row.name}`,
        isSelected: row.active,
        onChange: (next: boolean) => toggleSkill(row.skill, next),
      }
    : undefined;

export function useSkillsSections(): SettingsSection[] {
  const list = useSkills((state) => state.list);
  const failure = useSkills((state) => state.failure);

  useEffect(() => startSkills(), []);

  const space = list ? spaceRows(list) : [];
  const local = list ? localRows(list) : [];
  const failed = failure !== undefined && list === undefined;

  return [
    {
      id: "skills",
      title: "Skills",
      description:
        "Les skills actifs de l’espace sont donnés à l’agent : il lit leur SKILL.md quand une demande s’y prête.",
      isLoading: list === undefined && !failed,
      actions: [
        {
          id: "import",
          label: "Importer un skill…",
          icon: <FolderInput {...icon} />,
          onPress: () => chooseAndImportSkill(),
        },
        {
          id: "plugins",
          label: "Ouvrir dans Plugins",
          icon: <ExternalLink {...icon} />,
          onPress: () => openModules({ tab: "skills" }),
        },
      ],
      emptyMessage: failed
        ? `Les skills n’ont pas pu être lus : ${failure}`
        : "Aucun skill dans l’espace de travail. Importez-en un, ou un skill du poste ci-dessous.",
      content: space.length ? (
        <Table<SkillRow>
          label="Skills de l’espace de travail"
          columns={COLUMNS}
          rows={space}
          selectionMode="none"
          renderCell={cell}
          rowDescription={description}
          rowDescriptionPlacement="inline"
          onAction={(id) => openSkill(String(id).replace(/^space:/, ""))}
          cellSwitch={activeSwitch}
        />
      ) : undefined,
    },
    {
      id: "local-skills",
      title: "Skills du poste",
      description:
        "Ceux que Claude Code, Codex ou OpenCode trouvent déjà sur cet ordinateur. Importez-les pour les gérer ici.",
      isLoading: list === undefined && !failed,
      emptyMessage: failed ? "Illisibles pour l’instant." : "Aucun skill trouvé sur ce poste.",
      content: local.length ? (
        <Table<SkillRow>
          label="Skills du poste"
          columns={LOCAL_COLUMNS}
          rows={local}
          selectionMode="none"
          renderCell={cell}
          rowDescription={description}
          rowDescriptionPlacement="inline"
          rowActions={(row) =>
            row.skill.inSpace
              ? []
              : [
                  {
                    icon: <Download {...icon} />,
                    label: "Importer",
                    onPress: () => void importLocalSkill(row.skill),
                  },
                ]
          }
        />
      ) : undefined,
    },
  ];
}
