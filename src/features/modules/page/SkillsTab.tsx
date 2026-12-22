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
import { type Action, ListPage, type ListPageColumn, Modal, Select, Stack, Text } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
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
  toggleSkill,
} from "../../skills/model";
import { installAndActivate, offerRow, skillOffers } from "../../skills/offers";
import { type SkillCard, skillsApi, startSkills, useSkills } from "../../skills/store";
import { elementPolicy, POLICIES, startPolicies, type UpdatePolicy, usePolicies } from "../../updates/policy";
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

/** Un skill du poste s’importe tant que l’espace n’en a pas du même nom. */
const canImport = (row: SkillRow) => row.local && !row.skill.inSpace;

/** Actions d’un skill, communes à la ligne et à la fiche. */
function skillActions(t: AlfredMessages, row: SkillRow, withRemove: boolean): Action[] {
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
      // Un skill du poste sert là où il est, actif pour l’espace ; un skill de ce nom déjà dans l’espace s’active par lui.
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
            {
              id: "import",
              label: t.skills.import,
              icon: <Download {...icon} />,
              onPress: () => importLocalSkill(skill),
            },
          ]),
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
  // Un skill disponible n’est pas installé : rien à mettre à jour, aucune version d’avant.
  if (row.offer || row.skill.source !== "APM") return [];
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
  const hasUpdates = rows?.some((row) => row.update) ?? false;
  const columns: ListPageColumn<SkillRow>[] = [
    { id: "name", label: t.modules.marketplaces.name },
    { id: "description", label: t.modules.catalog.description },
    // Avec des mises à jour à montrer, l’origine laisse sa place : elle reste dans le filtre et dans la fiche.
    ...(hasUpdates ? [] : [{ id: "origin", label: s.origin, priority: 1 }]),
    // Version et mise à jour : seulement s’il y en a une à montrer. Sinon, la place va à la description, et
    // l’interrupteur reste visible sans défilement. Une version se lit comme un nombre, et se masque la première.
    ...(rows?.some((row) => row.version)
      ? [
          {
            id: "version",
            label: t.modules.dialogs.version,
            type: "number",
            sortable: false,
            priority: 2,
          } satisfies ListPageColumn<SkillRow>,
        ]
      : []),
    ...(hasUpdates
      ? [
          {
            id: "update",
            label: s.update,
            type: "status",
            statuses: updateStatuses(rows),
          } satisfies ListPageColumn<SkillRow>,
        ]
      : []),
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
    // Toujours visible, pas seulement au survol : importer un skill du poste absent de l’espace.
    ...(rows?.some(canImport)
      ? [
          {
            id: "import",
            label: t.skills.import,
            iconActions: (row) =>
              canImport(row)
                ? [
                    {
                      label: t.skills.importName(row.name),
                      icon: <Download {...icon} />,
                      onPress: () => importLocalSkill(row.skill),
                    },
                  ]
                : [],
          } satisfies ListPageColumn<SkillRow>,
        ]
      : []),
  ];
  const origins = [...new Set((rows ?? []).map((row) => row.origin))].map((origin) => ({ id: origin, label: origin }));

  const main = (
    <ListPage<SkillRow>
      title={t.modules.creator.tabs.dependencies}
      storageId="plugins/skills"
      rows={rows}
      columns={columns}
      itemName={s.itemName}
      // Pas de pied qui compte : le nombre se voit dans le tableau (D-665).
      count={false}
      // Sans APM, rien ne s’installe ni ne se met à jour : le dire ici. Sa version se lit dans « Ajouter ».
      summary={[apm && !apm.installed ? t.modules.creator.noApm : null]}
      filters={[{ id: "origin", label: s.origin, allLabel: s.allOrigins, options: origins }]}
      search={{ label: s.search }}
      selectedId={null}
      onSelect={(row) => {
        if (row) useModulesPage.setState({ skills: row.id });
      }}
      onOpen={(row) => useModulesPage.setState({ skills: row.id })}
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
          label: t.skills.importSkill,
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

  const close = () => useModulesPage.setState({ skills: null });
  const heading = (text: string) => (
    <Text as="h3" weight="strong">
      {text}
    </Text>
  );

  /** Un skill disponible dans un marketplace : ce qu’il fait, d’où il vient, et les skills de son paquet. */
  const offerBody = (row: SkillRow) => (
    <Stack gap={16}>
      {row.description ? <Text>{row.description}</Text> : null}
      <Text size="meta" tone="muted">
        {[row.offer?.plugin.install, s.onActivationValue].filter(Boolean).join(" · ")}
      </Text>
      <Stack gap={8}>
        {heading(`${s.packageSkills} · ${row.offer?.plugin.skills.length ?? 0}`)}
        {shortList(
          s.packageSkills,
          (row.offer?.plugin.skills ?? []).map((skill) => ({ id: skill, title: skill })),
        )}
      </Stack>
    </Stack>
  );

  /** Un skill de l’espace ou du poste : ce qu’il fait, ses instructions, ses fichiers ; sa version s’il vient d’APM. */
  const skillPanel = (row: SkillRow) => {
    const apmSkill = row.skill.source === "APM";
    const policy = apmSkill ? elementPolicy(policies, "skills", row.name, row.skill.marketplace) : null;
    return (
      <Stack gap={16}>
        {row.description ? <Text>{row.description}</Text> : null}
        <Text size="meta" tone="muted">
          {[
            row.local ? null : row.skill.modules?.length ? s.deliveredBy(row.skill.modules.join(", ")) : null,
            apmSkill ? row.skill.package : null,
            apmSkill ? `${versionText(t, row)} · ${rangeText(t, row)}` : null,
            apmSkill ? apmUpdateValue(t, row.name, apm) : null,
            row.skill.path,
          ]
            .filter(Boolean)
            .join(" · ")}
        </Text>
        {policy ? (
          <Select
            label={t.updates.policy}
            width="lg"
            options={[
              ...(policy.inherited
                ? [{ id: "inherit", label: t.updates.likeMarketplace(t.updates.policies[policy.inherited]) }]
                : []),
              ...POLICIES.map((id) => ({ id, label: t.updates.policies[id] })),
            ]}
            value={policy.own ?? "inherit"}
            onChange={(next) => {
              if (typeof next !== "string") return;
              void usePolicies
                .getState()
                .set({ scope: "skill", id: row.name }, next === "inherit" ? null : (next as UpdatePolicy));
            }}
          />
        ) : null}
        <Stack gap={8}>
          {heading(s.instructions)}
          {shown?.value ? (
            <Markdown headingLevel={4}>
              {skillBody(shown.value.body) + (shown.value.truncated ? `\n\n*${s.truncated}*` : "")}
            </Markdown>
          ) : (
            <Text tone="muted">{shown?.error ?? (shown ? s.emptySkillMd : t.modules.marketplaces.reading)}</Text>
          )}
        </Stack>
        {shown?.value && shown.value.files.length > 0 ? (
          <Stack gap={8}>
            {heading(`${s.files} · ${shown.value.files.length}${shown.value.complete ? "" : "+"}`)}
            {shortList(
              s.files,
              shown.value.files.map((file) => ({ id: file.path, title: file.path, meta: size(t, file.size) })),
            )}
          </Stack>
        ) : null}
      </Stack>
    );
  };

  // Rien de choisi : pas de fenêtre.
  const opened = row ? (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) close();
      }}
      size="lg"
      title={row.name}
      status={SKILL_STATUS[row.status]}
      description={row.origin}
      actions={[...skillActions(t, row, true), ...apmActions(t, row, apm)].map((action, index) =>
        index === 0 && !action.danger ? { ...action, primary: true } : action,
      )}
    >
      {row.offer ? offerBody(row) : skillPanel(row)}
    </Modal>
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
        {opened}
        {adding ? <AddSkillsDialog onClose={() => setAdding(false)} /> : null}
      </>
    ),
    detail: null,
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
      ? // Sans la version : l’étiquette tient dans sa colonne. La fiche dit la version et ce qui change.
        { label: s.approval, tone: "warning" }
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
