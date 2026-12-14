import { type ReactNode, useEffect, useRef, useState } from "react";
import {
  Accordion,
  Alert,
  Badge,
  Button,
  Checkbox,
  CheckboxGroup,
  Code,
  Modal,
  ProgressBar,
  RadioButtonGroup,
  Select,
  Stack as SocleStack,
  type StatusTone,
  TextArea,
  TextInput,
} from "socle-ui";
import { useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import type { ModuleSummary } from "../../lib/types";
import {
  type CatalogModule,
  catalogAccesses,
  type DependencyStep,
  errorMessage,
  type Marketplace,
  type ModuleAccess,
  type ModuleUpdate,
  marketplaceApi,
  type PublishInfo,
  type PublishProblem,
  publishProblems,
  type UpdatePlan,
} from "./api";
import { Bullets, Facts } from "./lists";

function AccessList({ accesses }: { accesses: ModuleAccess[] }) {
  const t = useT();
  return (
    <Bullets
      items={accesses.map((access) => ({
        key: `${access.kind}:${access.id}`,
        content: t.modules.dialogs.access(t.modules.access.kinds[access.kind], access.label),
      }))}
    />
  );
}

/** Dépendances posées avec le module : installées (et masquées du menu) ou mises à jour. */
function DependencySteps({ steps }: { steps: DependencyStep[] }) {
  const t = useT();
  if (steps.length === 0) return null;
  return (
    <SocleStack as="section" aria-label={t.modules.dialogs.dependencies}>
      <Stack gap="xs">
        <Text weight="strong">{t.modules.dialogs.dependencies}</Text>
        <Bullets
          items={steps.map((step) => ({
            key: step.module,
            content: t.modules.dialogs.dependencyStep(
              step.name,
              step.version,
              step.action === "install" ? t.modules.dialogs.importedWith : t.modules.dialogs.updatedWith,
            ),
          }))}
        />
      </Stack>
    </SocleStack>
  );
}

/** Lance l’opération d’une modale : attente, puis erreur gardée dans la modale si elle échoue. */
function useApply(action: () => Promise<void>) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const apply = async () => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (failure) {
      setError(errorMessage(failure));
      setBusy(false);
    }
  };
  return { busy, error, apply, setError };
}

const closeOn = (onClose: () => void) => (open: boolean) => {
  if (!open) onClose();
};

/** Détail d’une mise à jour avant de l’appliquer : notes, changements, nouveaux accès, modifications locales. */
export function UpdateDialog({
  update,
  onClose,
  onConfirm,
}: {
  update: ModuleUpdate;
  onClose: () => void;
  /** `replaceChanges` : l’utilisateur a choisi de remplacer les changements faits sur place. */
  onConfirm: (replaceChanges: boolean) => Promise<void>;
}) {
  const t = useT();
  const modified = update.locallyModified || update.edited;
  const { busy, error, apply } = useApply(() => onConfirm(modified));
  const { changes } = update;
  const unchanged =
    changes.pagesAdded.length +
      changes.pagesRemoved.length +
      changes.functionsAdded.length +
      changes.functionsRemoved.length ===
    0;
  return (
    <Modal
      isOpen
      size="lg"
      title={t.modules.dialogs.updateTitle(update.name)}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {modified ? t.modules.dialogs.keepMine : t.common.cancel}
          </Button>
          <Button
            variant={modified ? "danger" : "primary"}
            isPending={busy}
            isDisabled={Boolean(update.blocked)}
            onPress={() => void apply()}
          >
            {modified ? t.modules.dialogs.replaceMine : t.modules.dialogs.update}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <Text>{t.modules.dialogs.updateHint(update.current, update.available ?? "", update.marketplaceName)}</Text>
        {busy ? <ProgressBar label={t.modules.dialogs.updating(update.name)} /> : null}
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
        {update.blocked ? (
          <Alert announce tone="danger">
            {update.blocked}
          </Alert>
        ) : null}
        <DependencySteps steps={update.dependencies ?? []} />
        {modified ? (
          <Alert tone="warning" title={t.modules.dialogs.modifiedTitle}>
            {t.modules.dialogs.modifiedHint}
          </Alert>
        ) : null}
        {changes.newAccesses.length > 0 ? (
          <Alert tone="warning" title={t.modules.dialogs.newAccesses}>
            <AccessList accesses={changes.newAccesses} />
          </Alert>
        ) : null}
        <SocleStack as="section" aria-label={t.modules.dialogs.notes}>
          <Stack gap="xs">
            <Text weight="strong">{t.modules.dialogs.notes}</Text>
            {update.notes ? <Code block>{update.notes}</Code> : <Text>{t.modules.dialogs.noNotes}</Text>}
          </Stack>
        </SocleStack>
        <Facts title={t.modules.dialogs.pagesAdded} items={changes.pagesAdded} count />
        <Facts title={t.modules.dialogs.pagesRemoved} items={changes.pagesRemoved} count />
        <Facts title={t.modules.dialogs.functionsAdded} items={changes.functionsAdded} count />
        <Facts title={t.modules.dialogs.functionsRemoved} items={changes.functionsRemoved} count />
        {unchanged ? <Text>{t.modules.dialogs.unchanged}</Text> : null}
        {update.pinned ? <Text>{t.modules.dialogs.stillPinned}</Text> : null}
      </Stack>
    </Modal>
  );
}

/** Retrait d’un module importé, ou suppression d’un module développé ici ; l’utilisateur décide du sort de ses données. */
export function UninstallDialog({
  module,
  onClose,
  onConfirm,
}: {
  module: ModuleSummary;
  onClose: () => void;
  onConfirm: (deleteData: boolean) => Promise<void>;
}) {
  const t = useT();
  const [deleteData, setDeleteData] = useState(false);
  const { busy, error, apply } = useApply(() => onConfirm(deleteData));
  const installed = module.origin !== null && !module.origin.detached;
  const verb = installed ? t.modules.dialogs.remove : t.common.delete;
  return (
    <Modal
      isOpen
      title={installed ? t.modules.dialogs.removeTitle(module.name) : t.modules.dialogs.deleteTitle(module.name)}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {t.common.cancel}
          </Button>
          <Button variant="danger" isPending={busy} onPress={() => void apply()}>
            {verb}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <Text>
          {installed
            ? t.modules.dialogs.removeInstalled
            : (module.published ?? []).length > 0
              ? t.modules.dialogs.removePublished
              : t.modules.dialogs.removeLocal}
        </Text>
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
        <RadioButtonGroup
          label={t.modules.dialogs.data}
          value={deleteData ? "delete" : "keep"}
          isDisabled={busy}
          onChange={(value) => setDeleteData(value === "delete")}
        >
          <RadioButtonGroup.Option value="keep">{t.modules.dialogs.keepData}</RadioButtonGroup.Option>
          <RadioButtonGroup.Option value="delete">{t.modules.dialogs.deleteData}</RadioButtonGroup.Option>
        </RadioButtonGroup>
      </Stack>
    </Modal>
  );
}

/** Confirmation d’import : ce que le module contient, les modules dont il dépend et les accès qu’il demande. */
export function InstallDialog({
  module,
  marketplace,
  onClose,
  onConfirm,
}: {
  module: CatalogModule;
  marketplace: Marketplace;
  onClose: () => void;
  onConfirm: () => Promise<void>;
}) {
  const t = useT();
  const { busy, error, apply } = useApply(onConfirm);
  const accesses = catalogAccesses(module, t);
  return (
    <Modal
      isOpen
      size="lg"
      title={t.modules.dialogs.installTitle(module.name, module.version ?? "")}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {t.common.cancel}
          </Button>
          <Button variant="primary" isPending={busy} isDisabled={Boolean(module.blocked)} onPress={() => void apply()}>
            {t.modules.dialogs.install}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <Text>{t.modules.dialogs.installHint(marketplace.name)}</Text>
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
        {module.blocked ? (
          <Alert announce tone="danger">
            {module.blocked}
          </Alert>
        ) : null}
        {module.description ? <Text>{module.description}</Text> : null}
        {module.skill ? <Text>{t.modules.dialogs.withSkill(module.skill)}</Text> : null}
        <DependencySteps steps={module.dependencies ?? []} />
        <SocleStack as="section" aria-label={t.modules.dialogs.accesses}>
          <Stack gap="xs">
            <Text weight="strong">{t.modules.dialogs.accesses}</Text>
            {accesses.length > 0 ? (
              <>
                <AccessList accesses={accesses} />
                {accesses.some((access) => access.kind === "client") ? (
                  <Text>{t.modules.dialogs.clientToLink}</Text>
                ) : null}
              </>
            ) : (
              <Text>{t.modules.dialogs.noAccess}</Text>
            )}
          </Stack>
        </SocleStack>
        <Facts title={t.modules.contents.pages} items={(module.pages ?? []).map((page) => page.title)} count />
        <Facts
          title={t.modules.contents.functions}
          items={(module.functions ?? []).map((fn) => (fn.description ? `${fn.id} — ${fn.description}` : fn.id))}
          count
        />
      </Stack>
    </Modal>
  );
}

/**
 * Publication d’un module développé dans l’espace de travail (détaché, ou importé et modifié sur place) vers un marketplace : marketplace cible,
 * version, notes ; liste les problèmes si refusée.
 */
export function PublishDialog({
  module,
  marketplaces,
  onManage,
  onClose,
  onPublished,
}: {
  module: ModuleSummary;
  marketplaces: Marketplace[];
  /** Ouvre la rubrique Marketplace, où l’on en ajoute un. */
  onManage: () => void;
  onClose: () => void;
  onPublished: (version: string, marketplace: Marketplace) => void;
}) {
  const t = useT();
  // Un module importé modifié sur place se republie d’abord sur son marketplace d’origine.
  const sameUrl = (left: string, right: string) =>
    left.replace(/(\.git)?\/?$/, "") === right.replace(/(\.git)?\/?$/, "");
  const origin = module.origin && !module.origin.detached ? module.origin.marketplace : null;
  const [target, setTarget] = useState(
    (origin ? marketplaces.find((candidate) => sameUrl(candidate.url, origin))?.id : undefined) ??
      marketplaces[0]?.id ??
      "",
  );
  const [version, setVersion] = useState("");
  const [published, setPublished] = useState<string | null | undefined>(undefined);
  /** La dernière version publiée n’a pas pu être lue : ce n’est pas « jamais publié ». */
  const [unread, setUnread] = useState<string>();
  const [info, setInfo] = useState<PublishInfo | null>(null);
  const [notes, setNotes] = useState("");
  /** Des notes saisies à la main ne sont plus remplacées par celles du CHANGELOG.md. */
  const typedNotes = useRef(false);
  const [problems, setProblems] = useState<PublishProblem[]>([]);
  /** Une version saisie à la main n’est plus remplacée par la proposition. */
  const typed = useRef(false);
  const { busy, error, apply } = useApply(async () => {
    const marketplace = marketplaces.find((candidate) => candidate.id === target);
    if (!marketplace || !version.trim()) return;
    setProblems([]);
    try {
      const result = await marketplaceApi.publish(module.id, marketplace.id, version.trim(), notes.trim());
      onPublished(result.version, marketplace);
    } catch (failure) {
      setProblems(publishProblems(failure));
      throw failure;
    }
  });

  useEffect(() => {
    if (!target) return;
    let current = true;
    setPublished(undefined);
    setUnread(undefined);
    setInfo(null);
    marketplaceApi
      .suggestVersion(module.id, target)
      .then((suggestion) => {
        if (!current) return;
        setPublished(suggestion.published);
        setInfo(suggestion);
        if (!typed.current) setVersion(suggestion.version);
        if (!typedNotes.current) setNotes(suggestion.notes ?? "");
      })
      .catch((failure: unknown) => {
        // Proposition indisponible : la version se saisit à la main, la publication revérifiera.
        if (current) setUnread(errorMessage(failure));
      });
    return () => {
      current = false;
    };
  }, [module.id, target]);

  const hint = unread
    ? t.modules.dialogs.publishedUnread(unread)
    : published === undefined
      ? t.modules.dialogs.publishedLoading
      : published
        ? t.modules.dialogs.publishedLast(published)
        : t.modules.dialogs.neverPublished;

  return (
    <Modal
      isOpen
      title={t.modules.dialogs.publishTitle(module.name)}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {t.common.cancel}
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            isDisabled={!target || !version.trim()}
            onPress={() => void apply()}
          >
            {t.modules.dialogs.publish}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {marketplaces.length === 0 ? (
          <Alert tone="info" action={{ label: t.modules.dialogs.addMarketplace, onPress: onManage }}>
            {t.modules.dialogs.noMarketplace}
          </Alert>
        ) : (
          <Text>{t.modules.dialogs.publishHint}</Text>
        )}
        {error ? (
          <Alert announce tone="danger" title={t.modules.dialogs.publishFailed}>
            {error}
            {problems.length > 0 ? (
              <Bullets
                label={t.modules.dialogs.problems}
                items={problems.map((problem) => ({
                  key: `${problem.file}:${problem.line ?? ""}:${problem.message}`,
                  content: (
                    <>
                      <Code>{`${problem.file}${problem.line ? `:${problem.line}` : ""}`}</Code> — {problem.message}
                    </>
                  ),
                }))}
              />
            ) : null}
          </Alert>
        ) : null}
        <Select
          label={t.modules.dialogs.target}
          isRequired
          isDisabled={busy}
          value={target || null}
          options={marketplaces.map((marketplace) => ({ id: marketplace.id, label: marketplace.name }))}
          onChange={(id) => setTarget(id ?? "")}
        />
        <TextInput
          label={t.modules.dialogs.version}
          isRequired
          isDisabled={busy}
          description={target ? hint : undefined}
          placeholder="1.0.0"
          value={version}
          onChange={(value) => {
            typed.current = true;
            setVersion(value);
          }}
        />
        <TextArea
          label={t.modules.dialogs.notes}
          description={t.modules.dialogs.notesHint}
          isDisabled={busy}
          minRows={4}
          value={notes}
          onChange={(value) => {
            typedNotes.current = true;
            setNotes(value);
          }}
        />
        {info?.changedFiles && info.changedFiles.length > 0 ? (
          <SocleStack as="section" aria-label={t.modules.dialogs.changedFiles}>
            <Stack gap="xs">
              <Text weight="strong">
                {t.modules.dialogs.changedSince(info.published ?? info.local, info.changedFiles.length)}
              </Text>
              <ChangedFiles files={info.changedFiles} label={t.modules.dialogs.changedFiles} />
            </Stack>
          </SocleStack>
        ) : info?.publishedHere && !info.modified ? (
          <Text tone="muted">{t.modules.dialogs.noChange}</Text>
        ) : info && !info.publishedHere ? (
          <Text tone="muted">{t.modules.dialogs.firstPublication}</Text>
        ) : null}
      </Stack>
    </Modal>
  );
}

/** État d’un module pendant une opération en lot. */
type RowState = { state: "waiting" | "running" | "done" | "failed"; message?: string };

const rowTone: Record<RowState["state"], StatusTone> = {
  waiting: "pending",
  running: "info",
  done: "success",
  failed: "danger",
};

/** Une ligne d’un lot : le texte, puis son état une fois le lot lancé, puis le message d’échec. */
function BatchLine({ text, detail, row }: { text: string; detail?: ReactNode; row?: RowState }) {
  const t = useT();
  return (
    <Stack gap="xs">
      <Row gap="sm" wrap>
        <Text as="span">{text}</Text>
        {row ? <Badge tone={rowTone[row.state]}>{t.modules.dialogs.rowStates[row.state]}</Badge> : null}
      </Row>
      {detail}
      {row?.message ? (
        <Text tone="danger" size="meta">
          {row.message}
        </Text>
      ) : null}
    </Stack>
  );
}

/** Fichiers changés, en chasse fixe ; au-delà de quelques-uns, un repli. */
function ChangedFiles({ files, label }: { files: string[]; label: string }) {
  const t = useT();
  const shown = files.length > 9 ? files.slice(0, 8) : files;
  const rest = files.slice(shown.length);
  const bullets = (list: string[]) => (
    <Bullets label={label} items={list.map((file) => ({ key: file, content: <Code>{file}</Code> }))} />
  );
  return (
    <>
      {bullets(shown)}
      {rest.length > 0 ? <Accordion title={t.modules.lists.more(rest.length)}>{bullets(rest)}</Accordion> : null}
    </>
  );
}

/** Lance des opérations l’une après l’autre et suit l’état de chacune. */
function useBatch() {
  const [rows, setRows] = useState<Record<string, RowState>>({});
  const [phase, setPhase] = useState<"ready" | "running" | "done">("ready");
  const run = async (items: Array<{ id: string; action: () => Promise<unknown> }>) => {
    setPhase("running");
    setRows(Object.fromEntries(items.map((item) => [item.id, { state: "waiting" as const }])));
    for (const item of items) {
      setRows((current) => ({ ...current, [item.id]: { state: "running" } }));
      try {
        await item.action();
        setRows((current) => ({ ...current, [item.id]: { state: "done" } }));
      } catch (failure) {
        setRows((current) => ({ ...current, [item.id]: { state: "failed", message: errorMessage(failure) } }));
      }
    }
    setPhase("done");
  };
  const finished = Object.values(rows).filter((row) => row.state === "done" || row.state === "failed").length;
  const failed = Object.values(rows).filter((row) => row.state === "failed").length;
  return { rows, phase, run, finished, failed };
}

/**
 * « Tout mettre à jour » : d’abord le plan (après rafraîchissement des marketplaces), à confirmer ; puis l’état de
 * chaque module pendant la mise à jour, et son résultat, dans la même fenêtre.
 */
export function UpdateAllDialog({ onClose, onChanged }: { onClose: () => void; onChanged: () => Promise<void> }) {
  const t = useT();
  const [plan, setPlan] = useState<UpdatePlan | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const batch = useBatch();
  const busy = batch.phase === "running";

  useEffect(() => {
    let current = true;
    marketplaceApi
      .updatePlan()
      .then((loaded) => {
        if (current) setPlan(loaded);
      })
      .catch((failure) => {
        if (current) setLoadError(errorMessage(failure));
      });
    return () => {
      current = false;
    };
  }, []);

  const start = async () => {
    if (!plan) return;
    await batch.run(
      plan.update.map((item) => ({
        id: item.module,
        // Le plan vient de rafraîchir les marketplaces : chaque module part à la version vue.
        action: () => marketplaceApi.update(item.module, { version: item.to, refresh: false }),
      })),
    );
    await onChanged().catch(() => undefined);
  };

  const total = plan?.update.length ?? 0;
  const nothing = plan !== null && total + plan.kept.length + plan.blocked.length + plan.pinned.length === 0;
  return (
    <Modal
      isOpen
      size="lg"
      title={t.modules.dialogs.updateAll}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        batch.phase === "done" || nothing || loadError ? (
          <Button variant="primary" onPress={onClose}>
            {t.common.close}
          </Button>
        ) : (
          <>
            <Button onPress={onClose} isDisabled={busy}>
              {t.common.cancel}
            </Button>
            <Button variant="primary" isPending={busy} isDisabled={!plan || total === 0} onPress={() => void start()}>
              {total > 0 ? t.modules.dialogs.updateCount(total) : t.modules.dialogs.update}
            </Button>
          </>
        )
      }
    >
      <Stack gap="md">
        {loadError ? (
          <Alert announce tone="danger" title={t.modules.dialogs.checkFailed}>
            {loadError}
          </Alert>
        ) : null}
        {!plan && !loadError ? <ProgressBar label={t.modules.dialogs.checking} /> : null}
        {plan?.unreachable.map((marketplace) => (
          <Alert key={marketplace.marketplace} tone="warning" title={t.modules.dialogs.unreachable(marketplace.name)}>
            {t.modules.dialogs.unreachableHint(marketplace.message)}
          </Alert>
        ))}
        {nothing ? <Text>{t.modules.dialogs.upToDate}</Text> : null}
        {batch.phase !== "ready" ? (
          <ProgressBar label={t.modules.dialogs.processed} value={batch.finished} max={total} />
        ) : null}
        {batch.phase === "done" ? (
          <Alert announce tone={batch.failed > 0 ? "danger" : "success"}>
            {batch.failed > 0
              ? t.modules.dialogs.updatedWithFailures(total - batch.failed, batch.failed)
              : t.modules.dialogs.updated(total)}
          </Alert>
        ) : null}
        {plan && total > 0 ? (
          <SocleStack as="section" aria-label={t.modules.dialogs.toUpdate}>
            <Stack gap="xs">
              <Text weight="strong">{`${t.modules.dialogs.toUpdate} · ${total}`}</Text>
              <Text size="meta" tone="muted">
                {t.modules.dialogs.toUpdateHint}
              </Text>
              <Bullets
                items={plan.update.map((item) => ({
                  key: item.module,
                  content: (
                    <BatchLine
                      text={`${item.name} v${item.from} → v${item.to}`}
                      row={batch.rows[item.module]}
                      detail={
                        item.dependencies.length > 0 ? (
                          <Text size="meta" tone="muted">
                            {t.modules.dialogs.withDependencies(
                              item.dependencies
                                .map((step) =>
                                  step.action === "install"
                                    ? t.modules.dialogs.newDependency(step.name, step.version)
                                    : `${step.name} v${step.version}`,
                                )
                                .join(", "),
                            )}
                          </Text>
                        ) : undefined
                      }
                    />
                  ),
                }))}
              />
            </Stack>
          </SocleStack>
        ) : null}
        {plan && plan.kept.length > 0 ? (
          <SocleStack as="section" aria-label={t.modules.dialogs.kept}>
            <Stack gap="xs">
              <Text weight="strong">{`${t.modules.dialogs.kept} · ${plan.kept.length}`}</Text>
              <Text size="meta" tone="muted">
                {t.modules.dialogs.keptHint}
              </Text>
              <Bullets
                items={plan.kept.map((item) => ({
                  key: item.module,
                  content: (
                    <BatchLine
                      text={t.modules.dialogs.available(item.name, item.from, item.to)}
                      detail={
                        item.files && item.files.length > 0 ? (
                          <ChangedFiles files={item.files} label={t.modules.dialogs.changedFilesOf(item.name)} />
                        ) : (
                          <Text size="meta" tone="muted">
                            {item.files ? t.modules.dialogs.editedNoFile : t.modules.dialogs.filesUnknown}
                          </Text>
                        )
                      }
                    />
                  ),
                }))}
              />
            </Stack>
          </SocleStack>
        ) : null}
        {plan && plan.blocked.length > 0 ? (
          <SocleStack as="section" aria-label={t.modules.dialogs.blocked}>
            <Stack gap="xs">
              <Text weight="strong">{`${t.modules.dialogs.blocked} · ${plan.blocked.length}`}</Text>
              <Bullets
                items={plan.blocked.map((item) => ({
                  key: item.module,
                  content: (
                    <BatchLine
                      text={t.modules.dialogs.available(item.name, item.from, item.to)}
                      detail={
                        <Text size="meta" tone="muted">
                          {item.reason}
                        </Text>
                      }
                    />
                  ),
                }))}
              />
            </Stack>
          </SocleStack>
        ) : null}
        {plan && plan.pinned.length > 0 ? (
          <Facts
            title={t.modules.dialogs.pinned}
            items={plan.pinned.map((item) => t.modules.dialogs.pinnedItem(item.name, item.from, item.to))}
            count
          />
        ) : null}
      </Stack>
    </Modal>
  );
}

/**
 * Publication de plusieurs modules d’un coup sur un marketplace, dans l’ordre des dépendances : chaque module part à
 * la version proposée, avec les notes de son CHANGELOG.md ; l’état et le résultat de chacun restent dans la fenêtre.
 */
export function PublishManyDialog({
  marketplaces,
  onManage,
  onClose,
  onPublished,
}: {
  marketplaces: Marketplace[];
  onManage: () => void;
  onClose: () => void;
  onPublished: () => Promise<void>;
}) {
  const t = useT();
  const [target, setTarget] = useState(marketplaces[0]?.id ?? "");
  const [modules, setModules] = useState<PublishInfo[] | null>(null);
  const [stale, setStale] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const batch = useBatch();
  const busy = batch.phase === "running";

  useEffect(() => {
    if (!target) return;
    let current = true;
    setModules(null);
    setLoadError(null);
    marketplaceApi
      .publishPlan(target)
      .then((plan) => {
        if (!current) return;
        setModules(plan.modules);
        setStale(plan.stale);
        // Proposés d’office : les modules déjà publiés ici et changés depuis.
        setSelected(plan.modules.filter((info) => info.publishedHere && info.modified).map((info) => info.module));
      })
      .catch((failure) => {
        if (current) setLoadError(errorMessage(failure));
      });
    return () => {
      current = false;
    };
  }, [target]);

  const chosen = (modules ?? []).filter((info) => selected.includes(info.module));
  const start = async () => {
    // L’ordre du plan est celui des dépendances : une dépendance part avant le module qui s’en sert.
    await batch.run(
      chosen.map((info) => ({
        id: info.module,
        action: () => marketplaceApi.publish(info.module, target, info.version, info.notes),
      })),
    );
    await onPublished().catch(() => undefined);
  };

  const describe = (info: PublishInfo) => {
    const files = info.changedFiles;
    if (!info.publishedHere) return t.modules.dialogs.neverPublishedHere;
    if (!info.modified) return t.modules.dialogs.publishedUnchanged(info.published ?? info.local);
    return t.modules.dialogs.publishedChanged(info.published ?? info.local, files ? files.length : null);
  };

  return (
    <Modal
      isOpen
      size="lg"
      title={t.modules.dialogs.publishMany}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        batch.phase === "done" ? (
          <Button variant="primary" onPress={onClose}>
            {t.common.close}
          </Button>
        ) : (
          <>
            <Button onPress={onClose} isDisabled={busy}>
              {t.common.cancel}
            </Button>
            <Button variant="primary" isPending={busy} isDisabled={chosen.length === 0} onPress={() => void start()}>
              {chosen.length > 0 ? t.modules.dialogs.publishCount(chosen.length) : t.modules.dialogs.publish}
            </Button>
          </>
        )
      }
    >
      <Stack gap="md">
        {marketplaces.length === 0 ? (
          <Alert tone="info" action={{ label: t.modules.dialogs.addMarketplace, onPress: onManage }}>
            {t.modules.dialogs.noMarketplace}
          </Alert>
        ) : (
          <Text>{t.modules.dialogs.publishManyHint}</Text>
        )}
        {stale ? (
          <Alert tone="warning" title={t.modules.dialogs.stale}>
            {t.modules.dialogs.staleHint(stale)}
          </Alert>
        ) : null}
        {loadError ? (
          <Alert announce tone="danger">
            {loadError}
          </Alert>
        ) : null}
        <Select
          label={t.modules.dialogs.target}
          isRequired
          isDisabled={batch.phase !== "ready"}
          value={target || null}
          options={marketplaces.map((marketplace) => ({ id: marketplace.id, label: marketplace.name }))}
          onChange={(id) => setTarget(id ?? "")}
        />
        {target && !modules && !loadError ? <ProgressBar label={t.modules.dialogs.publishLoading} /> : null}
        {batch.phase !== "ready" ? (
          <ProgressBar label={t.modules.dialogs.publishedProgress} value={batch.finished} max={chosen.length} />
        ) : null}
        {batch.phase === "done" ? (
          <Alert announce tone={batch.failed > 0 ? "danger" : "success"}>
            {batch.failed > 0
              ? t.modules.dialogs.publishedWithFailures(chosen.length - batch.failed, batch.failed)
              : t.modules.dialogs.published(chosen.length)}
          </Alert>
        ) : null}
        {modules && batch.phase === "ready" ? (
          modules.length > 0 ? (
            <CheckboxGroup label={t.modules.dialogs.toPublish} value={selected} onChange={setSelected}>
              {modules.map((info) => (
                <Checkbox key={info.module} value={info.module} description={describe(info)}>
                  {`${info.name} → v${info.version}`}
                </Checkbox>
              ))}
            </CheckboxGroup>
          ) : (
            <Text>{t.modules.dialogs.nothingToPublish}</Text>
          )
        ) : null}
        {batch.phase !== "ready" ? (
          <Bullets
            label={t.modules.dialogs.publications}
            items={chosen.map((info) => ({
              key: info.module,
              content: <BatchLine text={`${info.name} v${info.version}`} row={batch.rows[info.module]} />,
            }))}
          />
        ) : null}
      </Stack>
    </Modal>
  );
}
