/**
 * Onglet Dépendances de la page Création (recette « Liste et fiche ») : APM (sa version, dans la description), puis
 * tous les skills, une ligne chacun, qu’un module les apporte ou non ; chacun se retire depuis sa ligne : ceux de l’espace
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
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { notify } from "../../../shell/notifications";
import { AddSkillsDialog, apmLine } from "../../skills/AddSkillsDialog";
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

function size(t: AlfredMessages, bytes: number): string {
  const units = t.modules.skillsTab.sizeUnits;
  if (bytes < 1000) return `${bytes} ${units.bytes}`;
  if (bytes < 1_000_000) return `${Math.round(bytes / 1000)} ${units.kilo}`;
  const mega = new Intl.NumberFormat(t.locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  return `${mega.format(bytes / 1_000_000)} ${units.mega}`;
}

/** Actions d’un skill, communes à la ligne et à la fiche. */
export function skillActions(t: AlfredMessages, row: SkillRow, withRemove: boolean): Action[] {
  const s = t.modules.skillsTab;
  const { skill, offer } = row;
  if (offer)
    return [
      {
        id: "install",
        label: s.installAndActivate,
        icon: <Download {...icon} />,
        primary: true,
        onPress: () => installAndActivate(offer),
      },
      ...(offer.market.url
        ? [{ id: "copy", label: t.modules.catalog.copyAddress, kind: "copy" as const, copyValue: offer.market.url }]
        : []),
    ];
  if (row.local)
    return [
      // Actif pour l’espace sans import ; une fois importé, c’est la copie de l’espace qui s’active.
      ...(skill.inSpace
        ? []
        : [
            {
              id: "toggle",
              label: skill.active ? s.deactivate : s.activate,
              icon: <Power {...icon} />,
              primary: true,
              onPress: () => toggleSkill(skill),
            },
          ]),
      {
        id: "import",
        label: s.importToSpace,
        icon: <Download {...icon} />,
        disabledReason: skill.inSpace ? s.alreadyInSpace : undefined,
        onPress: () => importLocalSkill(skill),
      },
      { id: "copy", label: s.copyPath, kind: "copy", copyValue: skill.path },
    ];
  return [
    {
      id: "toggle",
      label: skill.active ? s.deactivate : s.activate,
      icon: <Power {...icon} />,
      primary: true,
      onPress: () => toggleSkill(skill),
    },
    { id: "copy", label: s.copyPath, kind: "copy", copyValue: skill.path },
    ...(withRemove ? [moduleAction(t, skill)] : []),
    ...(withRemove
      ? [
          {
            id: "remove",
            label: s.remove,
            icon: <Trash2 {...icon} />,
            danger: true,
            disabledReason: skill.modules?.length ? s.usedByModule(skill.modules.join(", ")) : undefined,
            confirm: {
              title: s.removeTitle(skill.name),
              message: skill.source === "APM" ? s.removeApm : s.removeFolder,
              confirmLabel: t.modules.dialogs.remove,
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
function moduleAction(t: AlfredMessages, skill: SkillRow["skill"]): Action {
  const existing = skill.modules?.[0];
  return existing
    ? {
        id: "module",
        label: t.modules.skillsTab.openModule,
        icon: <Blocks {...icon} />,
        onPress: () => openModules({ module: existing }),
      }
    : {
        id: "module",
        label: t.modules.skillsTab.createModule,
        icon: <Blocks {...icon} />,
        onPress: () => createSkillModule(skill),
      };
}

/** Ce qui change dans une mise à jour APM, en mots. */
function updateText(t: AlfredMessages, update: ApmUpdate): string {
  const parts = [
    update.fromVersion && update.toVersion
      ? `${update.fromVersion} → ${update.toVersion}`
      : `${update.from.slice(0, 7)} → ${update.to.slice(0, 7)}`,
  ];
  if (update.functions.length) parts.push(t.modules.skillsTab.changedFunctions(update.functions.join(", ")));
  if (update.scripts.length) parts.push(t.modules.skillsTab.changedScripts(update.scripts.join(", ")));
  return parts.join(" ; ");
}

const failed = (title: string) => (error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error" });

/** Actions APM d’un skill : accepter une mise à jour qui touche ses fonctions, revenir à la version d’avant. */
function apmActions(t: AlfredMessages, row: SkillRow, status: ApmStatus | undefined): Action[] {
  if (row.skill.source !== "APM") return [];
  const s = t.modules.skillsTab;
  const pending = pendingUpdate(status, row.name);
  const major = majorUpdate(status, row.name);
  return [
    ...(major
      ? [
          {
            id: "apm-major",
            label: s.toVersion(major.toVersion ?? ""),
            icon: <RefreshCw {...icon} />,
            confirm: {
              title: s.toVersionTitle(major.package, major.toVersion ?? ""),
              message: s.majorHint(updateText(t, major), major.toVersion?.split(".")[0] ?? ""),
              confirmLabel: s.toThisVersion,
            },
            onPress: () =>
              apmApi
                .acceptUpdate(major.package, true)
                .then(
                  () => notify({ title: s.movedTo(major.package, major.toVersion ?? ""), tone: "success" }),
                  failed(s.updateFailed),
                ),
          } satisfies Action,
        ]
      : []),
    ...(pending
      ? [
          {
            id: "apm-update",
            label: t.modules.dialogs.update,
            icon: <RefreshCw {...icon} />,
            confirm: {
              title: s.updateTitle(pending.package),
              message: needsApproval(pending)
                ? s.approvalHint(updateText(t, pending))
                : s.updateHint(updateText(t, pending)),
              confirmLabel: t.modules.dialogs.update,
            },
            onPress: () =>
              apmApi
                .acceptUpdate(pending.package)
                .then(() => notify({ title: s.updated(pending.package), tone: "success" }), failed(s.updateFailed)),
          } satisfies Action,
        ]
      : []),
    {
      id: "apm-rollback",
      label: s.rollback,
      icon: <Undo2 {...icon} />,
      onPress: () =>
        apmApi.rollback().then(() => notify({ title: s.rolledBack, tone: "success" }), failed(s.rollbackFailed)),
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
  const t = useT();
  const s = t.modules.skillsTab;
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
  const rows = list ? [...skillRows(list).map((row) => withUpdate(t, row, apm)), ...offers.map(offerRow)] : undefined;
  const columns: ListPageColumn<SkillRow>[] = [
    { id: "name", label: t.modules.marketplaces.name },
    { id: "description", label: t.modules.catalog.description },
    { id: "origin", label: s.origin },
    // Une version se lit comme un nombre : alignée à droite, comme dans Modules.
    { id: "version", label: t.modules.dialogs.version, type: "number", sortable: false },
    { id: "update", label: s.update, type: "status", statuses: updateStatuses(rows) },
    {
      id: "active",
      label: s.active,
      switch: {
        label: (row) => s.activateName(row.name),
        // Un skill disponible s’installe puis s’active ; désactiver ne désinstalle rien.
        onChange: (row, next) =>
          row.offer ? (next ? installAndActivate(row.offer) : undefined) : toggleSkill(row.skill, next),
        // Un skill du poste déjà importé s’active dans l’espace, par sa copie.
        isDisabled: (row) => row.local && row.skill.inSpace,
      },
    },
  ];
  const origins = [...new Set((rows ?? []).map((row) => row.origin))].map((origin) => ({ id: origin, label: origin }));

  const main = (
    <ListPage<SkillRow>
      title={t.modules.creator.tabs.dependencies}
      description={apm ? (apm.installed ? apmLine(apm) : t.modules.creator.noApm) : undefined}
      storageId="plugins/skills"
      rows={rows}
      columns={columns}
      itemName={s.itemName}
      filters={[{ id: "origin", label: s.origin, allLabel: s.allOrigins, options: origins }]}
      search={{ label: s.search }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ skills: row?.id ?? null })}
      rowActions={(row) =>
        skillActions(t, row, true).filter((action) => action.id === "import" || action.id === "remove")
      }
      actions={[
        {
          id: "add",
          label: s.add,
          icon: <PackagePlus {...icon} />,
          primary: true,
          onPress: () => setAdding(true),
        },
        {
          id: "import",
          label: s.import,
          icon: <FolderInput {...icon} />,
          onPress: () => chooseAndImportSkill(),
        },
        ...(apm?.installed
          ? [
              {
                id: "apm-check",
                label: checking ? s.checking : s.check,
                icon: <RefreshCw {...icon} />,
                isDisabled: checking,
                onPress: () => apmApi.checkUpdates().catch(failed(t.modules.dialogs.checkFailed)),
              } satisfies Action,
            ]
          : []),
      ]}
      empty={{
        title: t.modules.marketplaces.noSkill,
        description: s.emptyHint,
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
      title: s.provenance,
      fields: [
        { id: "description", label: t.modules.catalog.description, value: row.description },
        { id: "origin", label: s.origin, value: row.origin },
        { id: "package", label: s.package, value: row.offer?.plugin.install ?? "" },
        { id: "arrival", label: s.onActivation, value: s.onActivationValue },
      ],
    },
    {
      id: "package",
      title: s.packageSkills,
      summary: String(row.offer?.plugin.skills.length ?? 0),
      content: shortList(
        s.packageSkills,
        (row.offer?.plugin.skills ?? []).map((skill) => ({ id: skill, title: skill })),
      ),
    },
  ];

  const sections = (row: SkillRow): DetailSection[] => [
    {
      id: "about",
      title: s.provenance,
      fields: [
        { id: "description", label: t.modules.catalog.description, value: row.description },
        { id: "origin", label: s.origin, value: row.origin },
        ...(row.local
          ? []
          : [
              {
                id: "module",
                label: t.modules.accounts.module,
                value: row.skill.modules?.join(", ") || t.modules.accounts.none,
              },
            ]),
        ...(row.skill.source === "APM"
          ? [
              { id: "package", label: s.package, value: row.skill.package ?? "" },
              { id: "version", label: t.modules.dialogs.version, value: versionText(t, row) },
              { id: "range", label: s.follows, value: rangeText(t, row) },
              skillPolicyField(t, row, policies),
              { id: "update", label: s.update, value: apmUpdateValue(t, row.name, apm) },
            ]
          : []),
        { id: "path", label: "SKILL.md", value: row.skill.path },
      ],
    },
    {
      id: "skill-md",
      title: s.instructions,
      empty: shown?.error ?? (shown ? s.emptySkillMd : t.modules.marketplaces.reading),
      content: shown?.value ? (
        <Markdown headingLevel={3}>
          {skillBody(shown.value.body) + (shown.value.truncated ? `\n\n*${s.truncated}*` : "")}
        </Markdown>
      ) : undefined,
    },
    {
      id: "files",
      title: s.files,
      summary: shown?.value ? String(shown.value.files.length) + (shown.value.complete ? "" : "+") : undefined,
      empty: shown?.error ?? (shown ? s.noFile : t.modules.marketplaces.reading),
      defaultCollapsed: true,
      content: shown?.value
        ? shortList(
            s.files,
            shown.value.files.map((file) => ({ id: file.path, title: file.path, meta: size(t, file.size) })),
          )
        : undefined,
    },
  ];

  // Rien de choisi : pas de panneau (D-651).
  const detail = row ? (
    <Drawer
      header={{
        title: row.name,
        subtitle: row.origin,
        status: SKILL_STATUS[row.status],
        actions: [...skillActions(t, row, true), ...apmActions(t, row, apm)],
      }}
      sections={row.offer ? offerSections(row) : sections(row)}
      isLoading={!row.offer && !shown}
    />
  ) : selected && list === undefined ? (
    <Drawer isLoading />
  ) : null;
  // Un skill retiré quitte le choix : le panneau se ferme.
  const gone = selected !== null && rows !== undefined && !row;
  useEffect(() => {
    if (gone) useModulesPage.setState({ skills: null });
  }, [gone]);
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
function updateBadge(
  t: AlfredMessages,
  row: SkillRow,
  status: ApmStatus | undefined,
): { label: string; tone: Tone } | undefined {
  const s = t.modules.skillsTab;
  const versioned = (text: string, update: ApmUpdate) => (update.toVersion ? `${text} ${update.toVersion}` : text);
  const major = majorUpdate(status, row.name);
  if (major) return { label: versioned(s.major, major), tone: "warning" };
  const pending = pendingUpdate(status, row.name);
  if (pending)
    return needsApproval(pending)
      ? { label: versioned(s.approval, pending), tone: "warning" }
      : { label: versioned(s.update, pending), tone: "info" };
  const held = heldUpdate(status, row.name);
  if (held) return { label: held.toVersion ? s.heldVersion(held.toVersion) : s.held, tone: "neutral" };
  if (keptUpdate(status, row.name)) return { label: s.kept, tone: "neutral" };
  return undefined;
}

function withUpdate(t: AlfredMessages, row: SkillRow, status: ApmStatus | undefined): SkillRow {
  if (row.skill.source !== "APM") return row;
  const badge = updateBadge(t, row, status);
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
function versionText(t: AlfredMessages, row: SkillRow): string {
  return row.skill.version ?? t.modules.skillsTab.noVersion;
}

/** Ce que suit un skill APM : une plage (`^1.2.0`) ou une version exacte (`v1.2.0`). */
function rangeText(t: AlfredMessages, row: SkillRow): string {
  const s = t.modules.skillsTab;
  const range = row.skill.range;
  if (!range) return row.skill.version ? s.exactVersion : s.defaultBranch;
  if (range.startsWith("^")) {
    const [major, minor] = range.slice(1).split(".");
    const line = major === "0" ? `0.${minor}` : (major ?? "");
    return s.rangeLine(range, line);
  }
  return s.rangeExact(range);
}

/** Politique de mise à jour d’un skill APM : la sienne, ou celle de son marketplace. */
function skillPolicyField(t: AlfredMessages, row: SkillRow, policies: UpdatePolicies | undefined) {
  const policy = elementPolicy(policies, "skills", row.name, row.skill.marketplace);
  return policyField({
    t,
    label: row.name,
    value: elementPolicyText(t, policy),
    selected: policy.own,
    inherited: policy.inherited,
    onChange: (next) => void usePolicies.getState().set({ scope: "skill", id: row.name }, next),
  });
}

/** État de mise à jour d’un skill APM, pour sa fiche. */
function apmUpdateValue(t: AlfredMessages, name: string, status: ApmStatus | undefined): string {
  const s = t.modules.skillsTab;
  const major = majorUpdate(status, name);
  if (major) return s.majorValue(major.toVersion ?? "", updateText(t, major));
  const pending = pendingUpdate(status, name);
  if (pending)
    return needsApproval(pending) ? s.approvalValue(updateText(t, pending)) : s.manualValue(updateText(t, pending));
  const held = heldUpdate(status, name);
  if (held) return s.heldValue(updateText(t, held));
  const kept = keptUpdate(status, name);
  if (kept) return s.keptValue(kept.modified.join(", "));
  if (!status?.updates.checkedAt) return s.notChecked;
  return s.upToDate(new Date(status.updates.checkedAt * 1000).toLocaleDateString(intlLocale()));
}
