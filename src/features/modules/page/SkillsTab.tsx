/**
 * Onglet Skills de la page Plugins (recette « Liste et fiche ») : tous les skills, une ligne chacun : ceux de l’espace
 * (dont ceux livrés par un module ou posés par APM), ceux que les harnais trouvent sur le poste, et ceux disponibles
 * dans les marketplaces de skills ajoutés. L’interrupteur « Actif » active un skill de l’espace, installe puis active
 * un skill disponible, et reste grisé pour un skill du poste (à importer d’abord). Désactiver ne désinstalle pas ;
 * « Retirer » désinstalle. La fiche est dans le panneau de détail (SKILL.md, fichiers, état).
 *
 * Chemin de chargement : la liste vient de `useSkills` (une commande locale, lue au premier affichage puis à chaque
 * changement) ; les skills disponibles s’y ajoutent quand le catalogue d’APM arrive (son cache, réseau seulement s’il
 * manque) ; un marketplace injoignable laisse la liste des skills de l’espace telle quelle ; la fiche lit le SKILL.md et les fichiers du skill choisi, à part, sans retenir la liste. Une fiche
 * qui change de skill garde l’ancienne jusqu’à la nouvelle ; une lecture abandonnée est ignorée.
 */
import { Blocks, Download, FolderInput, PackagePlus, Power, RefreshCw, Trash2, Undo2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { type Action, type DetailSection, Drawer, ListPage, type ListPageColumn } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import { intlLocale } from "../../../i18n/format";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog } from "../../skills/AddSkillsDialog";
import {
  type ApmStatus,
  type ApmUpdate,
  apmApi,
  heldUpdate,
  keptUpdate,
  majorUpdate,
  needsApproval,
  pendingUpdate,
  startApm,
  useApm,
} from "../../skills/apm";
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
import { installAndActivate, offerRow, skillOffers } from "../../skills/offers";
import { type SkillCard, skillsApi, startSkills, useSkills } from "../../skills/store";
import {
  elementPolicy,
  elementPolicyText,
  startPolicies,
  type UpdatePolicies,
  usePolicies,
} from "../../updates/policy";
import { policyField } from "../../updates/policyField";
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
  const { skill, offer } = row;
  if (offer)
    return [
      {
        id: "install",
        label: "Installer et activer",
        icon: <Download {...icon} />,
        primary: true,
        onPress: () => installAndActivate(offer),
      },
      ...(offer.market.url
        ? [{ id: "copy", label: "Copier l’adresse du marketplace", kind: "copy" as const, copyValue: offer.market.url }]
        : []),
    ];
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
              message:
                skill.source === "APM"
                  ? "APM le désinstalle. Vous pourrez le réinstaller depuis « Ajouter des skills »."
                  : "Son dossier part à la corbeille du système, d’où vous pouvez le récupérer.",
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

/** Ce qui change dans une mise à jour APM, en mots. */
function updateText(update: ApmUpdate): string {
  const parts = [
    update.fromVersion && update.toVersion
      ? `${update.fromVersion} → ${update.toVersion}`
      : `${update.from.slice(0, 7)} → ${update.to.slice(0, 7)}`,
  ];
  if (update.functions.length) parts.push(`fonctions nouvelles ou changées : ${update.functions.join(", ")}`);
  if (update.scripts.length) parts.push(`scripts changés : ${update.scripts.join(", ")}`);
  return parts.join(" ; ");
}

const failed = (title: string) => (error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error" });

/** Actions APM d’un skill : accepter une mise à jour qui touche ses fonctions, revenir à la version d’avant. */
function apmActions(row: SkillRow, status: ApmStatus | undefined): Action[] {
  if (row.skill.source !== "APM") return [];
  const pending = pendingUpdate(status, row.name);
  const major = majorUpdate(status, row.name);
  return [
    ...(major
      ? [
          {
            id: "apm-major",
            label: `Passer à la version ${major.toVersion}`,
            icon: <RefreshCw {...icon} />,
            confirm: {
              title: `Passer ${major.package} à la version ${major.toVersion} ?`,
              message: `Nouvelle version majeure (${updateText(major)}) : elle peut changer la façon dont le skill fonctionne. La plage suivie devient ${major.toVersion?.split(".")[0]}.x. La version actuelle reste gardée : vous pourrez y revenir.`,
              confirmLabel: "Passer à cette version",
            },
            onPress: () =>
              apmApi
                .acceptUpdate(major.package, true)
                .then(
                  () => notify({ title: `${major.package} passé à la version ${major.toVersion}`, tone: "success" }),
                  failed("Mise à jour impossible"),
                ),
          } satisfies Action,
        ]
      : []),
    ...(pending
      ? [
          {
            id: "apm-update",
            label: "Mettre à jour",
            icon: <RefreshCw {...icon} />,
            confirm: {
              title: `Mettre à jour ${pending.package} ?`,
              message: needsApproval(pending)
                ? `Cette version ajoute ou change des fonctions que l’agent pourra lancer (${updateText(pending)}).`
                : `Version ${updateText(pending)}. La version actuelle reste gardée : vous pourrez y revenir.`,
              confirmLabel: "Mettre à jour",
            },
            onPress: () =>
              apmApi
                .acceptUpdate(pending.package)
                .then(
                  () => notify({ title: `${pending.package} mis à jour`, tone: "success" }),
                  failed("Mise à jour impossible"),
                ),
          } satisfies Action,
        ]
      : []),
    {
      id: "apm-rollback",
      label: "Revenir à la version d’avant",
      icon: <Undo2 {...icon} />,
      onPress: () =>
        apmApi
          .rollback()
          .then(
            () => notify({ title: "Skills APM revenus à la version d’avant", tone: "success" }),
            failed("Retour impossible"),
          ),
    },
  ];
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
  const apm = useApm((state) => state.status);
  const checking = useApm((state) => state.checking);
  const markets = useApm((state) => state.marketplaces);
  const marketsFailure = useApm((state) => state.marketplacesFailure);
  const [adding, setAdding] = useState(false);

  const policies = usePolicies((state) => state.policies);
  useEffect(() => startSkills(), []);
  useEffect(() => startApm(), []);
  useEffect(() => startPolicies(), []);
  // Les skills disponibles se lisent dans le cache d’APM, à la première ouverture de l’onglet.
  useEffect(() => {
    if (apm?.installed && markets === undefined && marketsFailure === undefined)
      void useApm.getState().loadMarketplaces();
  }, [apm?.installed, markets, marketsFailure]);

  const offers = list ? skillOffers(markets, list.space) : [];
  const rows = list ? [...skillRows(list).map((row) => withUpdate(row, apm)), ...offers.map(offerRow)] : undefined;
  const columns: ListPageColumn<SkillRow>[] = [
    { id: "name", label: "Nom" },
    { id: "description", label: "Description" },
    { id: "origin", label: "Origine" },
    // Une version se lit comme un nombre : alignée à droite, comme dans Modules.
    { id: "version", label: "Version", type: "number", sortable: false },
    { id: "update", label: "Mise à jour", type: "status", statuses: updateStatuses(rows) },
    {
      id: "active",
      label: "Actif",
      switch: {
        label: (row) => `Activer ${row.name}`,
        // Un skill disponible s’installe puis s’active ; désactiver ne désinstalle rien.
        onChange: (row, next) =>
          row.offer ? (next ? installAndActivate(row.offer) : undefined) : toggleSkill(row.skill, next),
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
      summary={
        list ? [...skillsSummary(list), offers.length ? `${offers.length} disponibles` : ""].filter(Boolean) : undefined
      }
      filters={[{ id: "origin", label: "Origine", allLabel: "Toutes les origines", options: origins }]}
      search={{ label: "les skills" }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ skills: row?.id ?? null })}
      rowActions={(row) => skillActions(row, false).filter((action) => action.id === "import")}
      actions={[
        {
          id: "add",
          label: "Ajouter des skills…",
          icon: <PackagePlus {...icon} />,
          primary: true,
          onPress: () => setAdding(true),
        },
        {
          id: "import",
          label: "Importer un skill…",
          icon: <FolderInput {...icon} />,
          onPress: () => chooseAndImportSkill(),
        },
        ...(apm?.installed
          ? [
              {
                id: "apm-check",
                label: checking ? "Vérification des mises à jour…" : "Vérifier les mises à jour des skills APM",
                icon: <RefreshCw {...icon} />,
                isDisabled: checking,
                onPress: () => apmApi.checkUpdates().catch(failed("Vérification impossible")),
              } satisfies Action,
            ]
          : []),
      ]}
      empty={{
        title: "Aucun skill",
        description:
          "Ajoutez des skills depuis un marketplace ou un dépôt, ou importez le dossier d’un skill (avec son SKILL.md).",
      }}
      hasError={failure !== undefined}
      onRetry={() => useSkills.getState().load()}
      updatedAt={updatedAt}
    />
  );

  const row = rows?.find((candidate) => candidate.id === selected);
  const card = useCard(row?.skill.dir || undefined);
  const shown = card && card.dir === row?.skill.dir ? card : undefined;

  const offerSections = (row: SkillRow): DetailSection[] => [
    {
      id: "about",
      title: "Skill",
      fields: [
        { id: "description", label: "Description", value: row.description },
        { id: "origin", label: "Origine", value: row.origin },
        { id: "package", label: "Paquet APM", value: row.offer?.plugin.install ?? "" },
        { id: "arrival", label: "À l’activation", value: "Installé par APM après son scan de sécurité, puis activé" },
      ],
    },
    {
      id: "package",
      title: "Skills du paquet",
      summary: String(row.offer?.plugin.skills.length ?? 0),
      content: shortList(
        "Skills du paquet",
        (row.offer?.plugin.skills ?? []).map((skill) => ({ id: skill, title: skill })),
      ),
    },
  ];

  const sections = (row: SkillRow): DetailSection[] => [
    {
      id: "about",
      title: "Skill",
      fields: [
        { id: "description", label: "Description", value: row.description },
        { id: "origin", label: "Origine", value: row.origin },
        ...(row.local ? [] : [{ id: "module", label: "Module", value: row.skill.modules?.join(", ") || "Aucun" }]),
        ...(row.skill.source === "APM"
          ? [
              { id: "package", label: "Paquet APM", value: row.skill.package ?? "" },
              { id: "version", label: "Version", value: versionText(row) },
              { id: "range", label: "Suit", value: rangeText(row) },
              skillPolicyField(row, policies),
              { id: "update", label: "Mise à jour", value: apmUpdateValue(row.name, apm) },
            ]
          : []),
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
        actions: [...skillActions(row, true), ...apmActions(row, apm)],
      }}
      sections={row.offer ? offerSections(row) : sections(row)}
      isLoading={!row.offer && !shown}
    />
  ) : (
    <Drawer
      isNotFound={Boolean(selected) && list !== undefined}
      isLoading={Boolean(selected) && list === undefined}
      emptyMessage="Sélectionnez un skill pour voir sa fiche."
    />
  );
  return {
    main: (
      <>
        {main}
        {adding ? <AddSkillsDialog onClose={() => setAdding(false)} /> : null}
      </>
    ),
    detail,
  };
}

type Tone = "info" | "warning" | "neutral";

/**
 * Pastille « Mise à jour » d’un skill APM, dans la liste : la version disponible quand elle est connue. Une nouvelle
 * version majeure passe avant une mise à jour dans la plage : elle attend toujours l’accord.
 */
function updateBadge(row: SkillRow, status: ApmStatus | undefined): { label: string; tone: Tone } | undefined {
  const versioned = (text: string, update: ApmUpdate) => (update.toVersion ? `${text} ${update.toVersion}` : text);
  const major = majorUpdate(status, row.name);
  if (major) return { label: versioned("Majeure", major), tone: "warning" };
  const pending = pendingUpdate(status, row.name);
  if (pending)
    return needsApproval(pending)
      ? { label: versioned("Accord demandé", pending), tone: "warning" }
      : { label: versioned("Mise à jour", pending), tone: "info" };
  const held = heldUpdate(status, row.name);
  if (held) return { label: held.toVersion ? `Bloquée, ${held.toVersion} existe` : "Version bloquée", tone: "neutral" };
  if (keptUpdate(status, row.name)) return { label: "Modifié sur place", tone: "neutral" };
  return undefined;
}

function withUpdate(row: SkillRow, status: ApmStatus | undefined): SkillRow {
  if (row.skill.source !== "APM") return row;
  const badge = updateBadge(row, status);
  return { ...row, version: row.skill.version ?? "", update: badge?.label, updateTone: badge?.tone };
}

/** Les pastilles de la colonne « Mise à jour », d’après les lignes. */
function updateStatuses(rows: SkillRow[] | undefined) {
  return Object.fromEntries(
    (rows ?? [])
      .filter((row) => typeof row.update === "string")
      .map((row) => [row.update as string, { label: row.update as string, tone: row.updateTone as Tone }]),
  );
}

/** Version d’un skill APM, pour sa fiche. */
function versionText(row: SkillRow): string {
  return row.skill.version ?? "Sans version : le dépôt n’a pas de tag, le skill suit sa branche par défaut";
}

/** Ce que suit un skill APM : une plage (`^1.2.0`) ou une version exacte (`v1.2.0`). */
function rangeText(row: SkillRow): string {
  const range = row.skill.range;
  if (!range) return row.skill.version ? "Sa version exacte" : "La branche par défaut";
  if (range.startsWith("^")) {
    const [major, minor] = range.slice(1).split(".");
    const line = major === "0" ? `0.${minor}` : major;
    return `${range} : versions ${line}.x ; une nouvelle version majeure demande votre accord`;
  }
  return `${range} : cette version exacte`;
}

/** Politique de mise à jour d’un skill APM : la sienne, ou celle de son marketplace. */
function skillPolicyField(row: SkillRow, policies: UpdatePolicies | undefined) {
  const policy = elementPolicy(policies, "skills", row.name, row.skill.marketplace);
  return policyField({
    label: row.name,
    value: elementPolicyText(policy),
    selected: policy.own,
    inherited: policy.inherited,
    onChange: (next) => void usePolicies.getState().set({ scope: "skill", id: row.name }, next),
  });
}

/** État de mise à jour d’un skill APM, pour sa fiche. */
function apmUpdateValue(name: string, status: ApmStatus | undefined): string {
  const major = majorUpdate(status, name);
  if (major) return `Nouvelle version majeure ${major.toVersion}, en attente de votre accord : ${updateText(major)}.`;
  const pending = pendingUpdate(status, name);
  if (pending)
    return needsApproval(pending)
      ? `En attente de votre accord : ${updateText(pending)}.`
      : `Disponible, à appliquer à la main : ${updateText(pending)}.`;
  const held = heldUpdate(status, name);
  if (held) return `Version plus récente non appliquée (bloquée) : ${updateText(held)}.`;
  const kept = keptUpdate(status, name);
  if (kept) return `Gardé tel quel : des fichiers ont changé sur place (${kept.modified.join(", ")}).`;
  if (!status?.updates.checkedAt) return "Pas encore vérifiée";
  return `À jour (vérifié le ${new Date(status.updates.checkedAt * 1000).toLocaleDateString(intlLocale())})`;
}
