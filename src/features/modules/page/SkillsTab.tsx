/**
 * Onglet Skills de la page Plugins (recette « Liste et fiche ») : les skills de l’espace, puis ceux que les harnais
 * trouvent déjà sur le poste, une ligne chacun, avec l’interrupteur « Actif » (grisé pour un skill du poste, à importer
 * d’abord) ; la fiche dans le panneau de détail (SKILL.md, fichiers, état).
 *
 * Chemin de chargement : la liste vient de `useSkills` (une commande locale, lue au premier affichage puis à chaque
 * changement) ; la fiche lit le SKILL.md et les fichiers du skill choisi, à part, sans retenir la liste. Une fiche
 * qui change de skill garde l’ancienne jusqu’à la nouvelle ; une lecture abandonnée est ignorée.
 */
import { Blocks, Download, FolderInput, Power, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Action, type DetailSection, Drawer, ListPage, type ListPageColumn } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import {
  chooseAndImportSkill,
  createSkillModule,
  importLocalSkill,
  removeSkill,
  SKILL_STATUS,
  type SkillRow,
  skillRows,
  skillsSummary,
  toggleSkill,
} from "../../skills/model";
import { type SkillCard, skillsApi, startSkills, useSkills } from "../../skills/store";
import { errorMessage } from "../api";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

/** Le SKILL.md sans son en-tête YAML : nom et description sont déjà dans la fiche. */
export function skillBody(text: string): string {
  if (!text.startsWith("---")) return text;
  const end = text.indexOf("\n---", 3);
  return end === -1 ? text : text.slice(end + 4).replace(/^\r?\n/, "");
}

function size(bytes: number): string {
  if (bytes < 1000) return `${bytes} o`;
  if (bytes < 1_000_000) return `${Math.round(bytes / 1000)} ko`;
  return `${(bytes / 1_000_000).toFixed(1).replace(".", ",")} Mo`;
}

/** Actions d’un skill, communes à la ligne et à la fiche. */
export function skillActions(row: SkillRow, withRemove: boolean): Action[] {
  const { skill } = row;
  if (row.local)
    return [
      {
        id: "import",
        label: "Importer dans l’espace",
        icon: <Download {...icon} />,
        primary: true,
        disabledReason: skill.inSpace ? "Un skill de ce nom est déjà dans l’espace de travail." : undefined,
        onPress: () => importLocalSkill(skill),
      },
      { id: "copy", label: "Copier le chemin du SKILL.md", kind: "copy", copyValue: skill.path },
    ];
  return [
    {
      id: "toggle",
      label: skill.active ? "Désactiver" : "Activer",
      icon: <Power {...icon} />,
      primary: true,
      onPress: () => toggleSkill(skill),
    },
    { id: "copy", label: "Copier le chemin du SKILL.md", kind: "copy", copyValue: skill.path },
    ...(withRemove ? [moduleAction(skill)] : []),
    ...(withRemove
      ? [
          {
            id: "remove",
            label: "Retirer de l’espace…",
            icon: <Trash2 {...icon} />,
            danger: true,
            disabledReason: skill.modules?.length
              ? `Le module ${skill.modules.join(", ")} s’appuie sur ce skill : retirez d’abord le module.`
              : undefined,
            confirm: {
              title: `Retirer ${skill.name} de l’espace de travail ?`,
              message: "Son dossier part à la corbeille du système, d’où vous pouvez le récupérer.",
              confirmLabel: "Retirer",
            },
            onPress: () => removeSkill(skill),
          } satisfies Action,
        ]
      : []),
  ];
}

/**
 * Module de sécurité du skill : le créer (comptes, coffre, accords, journal ; sans page), ou ouvrir celui qui
 * s’appuie déjà sur lui.
 */
function moduleAction(skill: SkillRow["skill"]): Action {
  const existing = skill.modules?.[0];
  return existing
    ? {
        id: "module",
        label: "Ouvrir le module",
        icon: <Blocks {...icon} />,
        onPress: () => openModules({ module: existing }),
      }
    : {
        id: "module",
        label: "Créer un module pour ce skill",
        icon: <Blocks {...icon} />,
        onPress: () => createSkillModule(skill),
      };
}

/** SKILL.md et fichiers du skill choisi, lus à part ; l’ancienne fiche reste jusqu’à la nouvelle. */
function useCard(dir: string | undefined) {
  const [card, setCard] = useState<{ dir: string; value?: SkillCard; error?: string }>();
  useEffect(() => {
    if (!dir) return;
    let current = true;
    skillsApi.read(dir).then(
      (value) => current && setCard({ dir, value }),
      (error) => current && setCard({ dir, error: errorMessage(error) }),
    );
    return () => {
      current = false;
    };
  }, [dir]);
  return card;
}

export function useSkillsTab(): { main: ReactNode; detail: ReactNode } {
  const list = useSkills((state) => state.list);
  const failure = useSkills((state) => state.failure);
  const updatedAt = useSkills((state) => state.updatedAt);
  const selected = useModulesPage((state) => state.skills);

  useEffect(() => startSkills(), []);

  const rows = list ? skillRows(list) : undefined;
  const columns: ListPageColumn<SkillRow>[] = [
    { id: "name", label: "Nom" },
    { id: "description", label: "Description" },
    { id: "origin", label: "Origine" },
    {
      id: "active",
      label: "Actif",
      switch: {
        label: (row) => `Activer ${row.name}`,
        onChange: (row, next) => toggleSkill(row.skill, next),
        isDisabled: (row) => row.local,
      },
    },
  ];
  const origins = [...new Set((rows ?? []).map((row) => row.origin))].map((origin) => ({ id: origin, label: origin }));

  const main = (
    <ListPage<SkillRow>
      title="Skills"
      description="Des consignes, des scripts et des références que l’agent lit quand une demande s’y prête. Seuls les skills actifs de l’espace lui sont donnés."
      storageId="plugins/skills"
      rows={rows}
      columns={columns}
      itemName={{ one: "skill", other: "skills" }}
      summary={list ? skillsSummary(list) : undefined}
      filters={[{ id: "origin", label: "Origine", allLabel: "Toutes les origines", options: origins }]}
      search={{ label: "les skills" }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ skills: row?.id ?? null })}
      rowActions={(row) => skillActions(row, false).filter((action) => action.id === "import")}
      actions={[
        {
          id: "import",
          label: "Importer un skill…",
          icon: <FolderInput {...icon} />,
          primary: true,
          onPress: () => chooseAndImportSkill(),
        },
      ]}
      empty={{
        title: "Aucun skill",
        description: "Importez le dossier d’un skill (avec son SKILL.md) pour que l’agent puisse s’en servir.",
      }}
      hasError={failure !== undefined}
      onRetry={() => useSkills.getState().load()}
      updatedAt={updatedAt}
    />
  );

  const row = rows?.find((candidate) => candidate.id === selected);
  const card = useCard(row?.skill.dir);
  const shown = card && card.dir === row?.skill.dir ? card : undefined;

  const sections = (row: SkillRow): DetailSection[] => [
    {
      id: "about",
      title: "Skill",
      fields: [
        { id: "description", label: "Description", value: row.description },
        { id: "origin", label: "Origine", value: row.origin },
        ...(row.local ? [] : [{ id: "module", label: "Module", value: row.skill.modules?.join(", ") || "Aucun" }]),
        { id: "path", label: "SKILL.md", value: row.skill.path },
      ],
    },
    {
      id: "skill-md",
      title: "Consignes",
      empty: shown?.error ?? (shown ? "SKILL.md vide" : "Lecture…"),
      content: shown?.value ? (
        <Markdown headingLevel={3}>
          {skillBody(shown.value.body) + (shown.value.truncated ? "\n\n*SKILL.md coupé : il dépasse 256 Ko.*" : "")}
        </Markdown>
      ) : undefined,
    },
    {
      id: "files",
      title: "Fichiers",
      summary: shown?.value ? String(shown.value.files.length) + (shown.value.complete ? "" : "+") : undefined,
      empty: shown?.error ?? (shown ? "Aucun fichier" : "Lecture…"),
      defaultCollapsed: true,
      content: shown?.value
        ? shortList(
            "Fichiers",
            shown.value.files.map((file) => ({ id: file.path, title: file.path, meta: size(file.size) })),
          )
        : undefined,
    },
  ];

  const detail = row ? (
    <Drawer
      header={{
        title: row.name,
        subtitle: row.origin,
        status: SKILL_STATUS[row.status],
        actions: skillActions(row, true),
      }}
      sections={sections(row)}
      isLoading={!shown}
    />
  ) : (
    <Drawer
      isNotFound={Boolean(selected) && list !== undefined}
      isLoading={Boolean(selected) && list === undefined}
      emptyMessage="Sélectionnez un skill pour voir sa fiche."
    />
  );
  return { main, detail };
}
