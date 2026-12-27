/**
 * Réglages › Skills, en trois onglets : ceux de l’espace, ceux de l’ordinateur, ceux que proposent les sources. Une
 * ligne par skill, et sa fenêtre pour le lire. Mettre un skill à l’arrêt ne le retire pas.
 *
 * Chemin de chargement : la liste vient de `useSkills` (une commande locale, lue au premier affichage puis à chaque
 * changement) ; l’état d’APM et ce que proposent les sources arrivent ensuite, de leur cache, le réseau seulement s’il
 * manque ; une source muette laisse les skills de l’espace tels quels. La fenêtre lit le SKILL.md du skill choisi, à
 * part, sans retenir la liste ; une lecture abandonnée est ignorée.
 */
import {
  Blocks,
  Download,
  FileText,
  FolderInput,
  Laptop,
  Plus,
  Power,
  RefreshCw,
  Sparkles,
  Trash2,
  Undo2,
} from "lucide-react";
import { useEffect, useState } from "react";
import {
  type Action,
  Alert,
  Button,
  EmptyState,
  Modal,
  Select,
  type Setting,
  type SettingsSection,
  Stack,
  Text,
  type Thing,
} from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import { type AlfredMessages, useT } from "../../../i18n";
import { intlLocale } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
import { useRetain } from "../../../shell/domainStore";
import { listIcon } from "../../../shell/icons";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { AgentLogoIcon } from "../../roster/agentLogo";
import { knownAgents, rosterStore } from "../../roster/store";
import { openSettings } from "../../settings/open";
import { AddSkillsDialog } from "../../skills/AddSkillsDialog";
import {
  type ApmMarketplace,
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
  marketplacePolicy,
  POLICIES,
  startPolicies,
  type UpdatePolicy,
  usePolicies,
} from "../../updates/policy";
import { shortList } from "../lists";
import { moduleTile } from "../moduleTile";
import { sourceActions, sourcePolicy, useOpenedList, windowsSection } from "./ModulesRubric";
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

/** Un skill de l’espace, de l’ordinateur ou d’une source, ouvert dans sa fenêtre : ce qu’il dit et ce qu’on en fait. */
function SkillWindow({ row, onClose }: { row: SkillRow; onClose: () => void }) {
  const t = useT();
  const s = t.modules.skillsTab;
  const apm = useApm((state) => state.status);
  const policies = usePolicies((state) => state.policies);
  useEffect(() => startPolicies(), []);
  const card = useCard(row.skill.dir || undefined);
  const shown = card && card.dir === row.skill.dir ? card : undefined;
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

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) onClose();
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
  );
}

const byName = (a: SkillRow, b: SkillRow) => a.name.localeCompare(b.name, intlLocale());
const openRow = (id: string) => useModulesPage.setState({ skills: id });

/** Ce que les trois onglets partagent : les skills, l’état d’APM, et la fenêtre du skill ouvert. */
function useSkillsView() {
  const list = useSkills((state) => state.list);
  const failure = useSkills((state) => state.failure);
  const apm = useApm((state) => state.status);
  const markets = useApm((state) => state.marketplaces);
  const marketsFailure = useApm((state) => state.marketplacesFailure);
  const selected = useModulesPage((state) => state.skills);
  useOpenedList("skills");
  useEffect(() => startSkills(), []);
  useEffect(() => startApm(), []);

  const rows = list ? skillRows(list).sort(byName) : undefined;
  const offers = (list ? skillOffers(markets, list.space) : []).map(offerRow).sort(byName);
  const row = [...(rows ?? []), ...offers].find((candidate) => candidate.id === selected);
  const isRead = selected?.startsWith("offer:") ? markets !== undefined && rows !== undefined : rows !== undefined;
  // Un skill retiré quitte le choix : sa fenêtre se ferme.
  const gone = selected !== null && isRead && !row;
  useEffect(() => {
    if (gone) useModulesPage.setState({ skills: null });
  }, [gone]);
  const close = () => useModulesPage.setState({ skills: null });
  return {
    space: rows?.filter((one) => !one.local),
    local: rows?.filter((one) => one.local),
    offers,
    failure,
    apm,
    markets,
    marketsFailure,
    opened: row ? <SkillWindow key={row.id} row={row} onClose={close} /> : null,
  };
}

const openAction = (t: AlfredMessages, row: SkillRow): Action => ({
  id: "open",
  label: t.rubrics.openPage,
  icon: listIcon(FileText),
  onPress: () => openRow(row.id),
});

/** Le store change la valeur tout de suite et la rend si le cœur refuse : la ligne la suit, sans attendre de promesse. */
const toggleOf = (row: SkillRow) => ({
  value: row.active,
  onChange: (on: boolean) => {
    void toggleSkill(row.skill, on);
  },
});

/** La liste n’a pas pu être lue : ce n’est pas « aucun skill ». */
function unread(t: AlfredMessages, failure: string): SettingsSection {
  return {
    id: "failure",
    content: (
      <Alert
        tone="danger"
        title={t.rubrics.skills.unread}
        action={{ label: t.common.retry, onPress: () => void useSkills.getState().load() }}
      >
        {failure}
      </Alert>
    ),
  };
}

/** Onglet « Dans cet espace » : un skill par ligne, qui s’en sert, d’où il vient. */
export function useSpaceSkillsView(): RubricView {
  const t = useT();
  const s = t.modules.skillsTab;
  const r = t.rubrics.skills;
  const { space, failure, apm, opened } = useSkillsView();
  const checking = useApm((state) => state.checking);
  const snapshot = useShell((state) => state.snapshot);
  useRetain(rosterStore);
  const roster = rosterStore.useStore((state) => state.data);

  const usedBy = (row: SkillRow): Thing[] => [
    ...(row.skill.modules ?? []).map((module) => ({
      id: `module:${module}`,
      label: snapshot?.modules.find((one) => one.id === module)?.name || module,
      ...moduleTile(module, snapshot?.sections),
    })),
    ...knownAgents(roster)
      .filter((agent) => agent.skills.includes(row.name))
      .map((agent) => ({
        id: `agent:${agent.id}`,
        label: agent.name,
        icon: <AgentLogoIcon id={agent.id} icon={agent.icon} iconUrl={agent.iconUrl} glyph={agent.glyph} size={14} />,
        ...(agent.hue ? { hue: agent.hue } : {}),
        isAgent: true,
      })),
  ];
  const rowOf = (row: SkillRow): Setting => ({
    id: row.id,
    type: "item",
    label: row.name,
    usedBy: usedBy(row),
    status: { text: row.skill.marketplace ?? row.skill.package ?? r.yours },
    toggle: toggleOf(row),
    actions: [
      ...apmActions(t, row, apm).filter((action) => action.id !== "apm-rollback"),
      openAction(t, row),
      ...skillActions(t, row, true)
        .filter((action) => action.id === "remove")
        .map((action) => ({ ...action, label: r.remove })),
    ],
  });
  return {
    actions: apm?.installed
      ? [
          {
            id: "apm-check",
            kind: "refresh",
            label: s.check,
            isRefreshing: checking,
            onPress: () => apmApi.checkUpdates().catch(failed(t.modules.dialogs.checkFailed)),
          },
        ]
      : [],
    sections: [
      ...(failure ? [unread(t, failure)] : []),
      space?.length === 0
        ? {
            id: "space",
            content: (
              <EmptyState
                icon={<Sparkles aria-hidden="true" />}
                title={r.none}
                action={
                  <Button variant="primary" icon={listIcon(Plus)} onPress={() => openSettings("skills:decouvrir")}>
                    {r.choose}
                  </Button>
                }
              />
            ),
          }
        : { id: "space", isLoading: !space && !failure, filterLabel: r.find, settings: (space ?? []).map(rowOf) },
      ...windowsSection(opened),
    ],
  };
}

/** Onglet « Sur l’ordinateur » : les skills que les agents de l’ordinateur ont déjà, à copier ici ou à utiliser là-bas. */
export function useComputerSkillsView(): RubricView {
  const t = useT();
  const r = t.rubrics.skills;
  const { local, failure, opened } = useSkillsView();
  const rowOf = (row: SkillRow): Setting => ({
    id: row.id,
    type: "item",
    label: row.name,
    detail: row.skill.origin,
    // Déjà dans l’espace : il s’active là-bas, par sa copie.
    ...(row.skill.inSpace ? { status: { text: r.alreadyHere, tone: "success" as const } } : { toggle: toggleOf(row) }),
    actions: [
      ...(row.skill.inSpace
        ? []
        : [
            {
              id: "import",
              label: r.copyHere,
              icon: listIcon(Plus),
              primary: true,
              onPress: () => importLocalSkill(row.skill),
            },
          ]),
      openAction(t, row),
    ],
  });
  return {
    actions: [
      {
        id: "import-folder",
        label: r.importFolder,
        icon: listIcon(FolderInput),
        primary: true,
        onPress: () => chooseAndImportSkill(),
      },
    ],
    sections: [
      ...(failure ? [unread(t, failure)] : []),
      local?.length === 0
        ? { id: "computer", content: <EmptyState icon={<Laptop aria-hidden="true" />} title={r.noneHere} /> }
        : { id: "computer", isLoading: !local && !failure, filterLabel: r.find, settings: (local ?? []).map(rowOf) },
      ...windowsSection(opened),
    ],
  };
}

/** Première phrase d’une description : une ligne suffit pour choisir, le reste est dans la fenêtre. */
const firstSentence = (text: string) => /^.*?[.!?](?=\s|$)/s.exec(text)?.[0] ?? text;

/** Onglet « Découvrir » : ce que chaque source propose et que l’espace n’a pas. */
export function useOfferedSkillsView(): RubricView {
  const t = useT();
  const r = t.rubrics.skills;
  const sources = t.rubrics.sources;
  const { offers, failure, apm, markets, marketsFailure, opened } = useSkillsView();
  const policies = usePolicies((state) => state.policies);
  const [adding, setAdding] = useState(false);
  const [reading, setReading] = useState(false);
  useEffect(() => startPolicies(), []);
  // Les skills proposés se lisent dans le cache d’APM, à la première ouverture de l’onglet.
  useEffect(() => {
    if (apm?.installed && markets === undefined && marketsFailure === undefined)
      void useApm.getState().loadMarketplaces();
  }, [apm?.installed, markets, marketsFailure]);

  const read = () => {
    setReading(true);
    return useApm
      .getState()
      .loadMarketplaces(true)
      .finally(() => setReading(false));
  };
  const rowOf = (row: SkillRow): Setting => ({
    id: row.id,
    type: "item",
    label: row.name,
    description: firstSentence(row.description) || undefined,
    actions: [
      {
        id: "install",
        label: r.add,
        icon: listIcon(Plus),
        primary: true,
        onPress: () => (row.offer ? installAndActivate(row.offer) : undefined),
      },
      openAction(t, row),
    ],
  });
  const sourceSection = (market: ApmMarketplace): SettingsSection => {
    const own = offers.filter((row) => row.offer?.market.name === market.name);
    return {
      id: `source-${market.name}`,
      title: market.name,
      filterLabel: r.find,
      actions: sourceActions(
        { url: market.url ?? "", name: market.name },
        t.modules.marketplaces.removeSkills,
        () => apmApi.removeMarketplace(market.name),
        t,
      ),
      settings: [
        ...(sourcePolicy("skills", market.name, marketplacePolicy(policies, "skills", market.name), t) ?? []),
        ...own.map(rowOf),
      ],
      ...(market.error || !own.length
        ? {
            content: market.error ? (
              <Alert tone="warning" title={r.silent} action={{ label: t.common.retry, onPress: () => void read() }}>
                {market.error}
              </Alert>
            ) : (
              <Text tone="muted">{sources.nothing}</Text>
            ),
          }
        : {}),
    };
  };
  const problem = failure ?? marketsFailure;
  const isMissing = apm?.installed === false;
  const isEmpty = !markets?.length && (markets !== undefined || isMissing);
  const addSource = (
    <Button variant="primary" icon={listIcon(Plus)} onPress={() => setAdding(true)}>
      {sources.add}
    </Button>
  );
  return {
    actions: [
      ...(markets?.length
        ? [
            {
              id: "check",
              kind: "refresh" as const,
              label: sources.refresh,
              isRefreshing: reading,
              onPress: () => void read(),
            },
          ]
        : []),
      // Sans source, l’invitation au milieu de la page porte déjà ce bouton.
      ...(isEmpty
        ? []
        : [{ id: "add", label: sources.add, icon: listIcon(Plus), primary: true, onPress: () => setAdding(true) }]),
    ],
    sections: [
      ...(problem
        ? [
            {
              id: "failure",
              content: (
                <Alert
                  tone="danger"
                  title={sources.unread}
                  action={{ label: t.common.retry, onPress: () => void read() }}
                >
                  {problem}
                </Alert>
              ),
            },
          ]
        : []),
      ...(markets?.length
        ? markets.map(sourceSection)
        : isEmpty
          ? [
              {
                id: "sources",
                // Sans APM, le programme qui les télécharge, la fenêtre d’ajout l’installe d’abord.
                content: (
                  <EmptyState
                    icon={<Sparkles aria-hidden="true" />}
                    title={isMissing ? t.modules.creator.noApm : r.noSource}
                    action={addSource}
                  />
                ),
              },
            ]
          : problem
            ? []
            : [{ id: "sources", isLoading: true, settings: [] }]),
      ...windowsSection(
        opened || adding ? (
          <>
            {opened}
            {adding ? <AddSkillsDialog onClose={() => setAdding(false)} /> : null}
          </>
        ) : null,
      ),
    ],
  };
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
