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
  type StatusTone,
  TextArea,
  TextInput,
} from "socle-ui";
import { Row, Stack, Text } from "../../kit";
import type { ModuleSummary } from "../../lib/types";
import {
  accessKindLabel,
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
  return (
    <Bullets
      items={accesses.map((access) => ({
        key: `${access.kind}:${access.id}`,
        content: `${accessKindLabel[access.kind]} : ${access.label}`,
      }))}
    />
  );
}

/** Dépendances posées avec le module : installées (et masquées du menu) ou mises à jour. */
function DependencySteps({ steps }: { steps: DependencyStep[] }) {
  if (steps.length === 0) return null;
  return (
    <section aria-label="Modules dont il dépend, du même marketplace">
      <Stack gap="xs">
        <Text weight="strong">Modules dont il dépend, du même marketplace</Text>
        <Bullets
          items={steps.map((step) => ({
            key: step.module,
            content: `${step.name} v${step.version} : ${
              step.action === "install"
                ? "importé avec lui, désactivé (à activer dans Réglages → Modules)"
                : "mis à jour avec lui (même version majeure)"
            }`,
          }))}
        />
      </Stack>
    </section>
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
      title={`Mettre à jour ${update.name}`}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            {modified ? "Garder ma version" : "Annuler"}
          </Button>
          <Button
            variant={modified ? "danger" : "primary"}
            isPending={busy}
            isDisabled={Boolean(update.blocked)}
            onPress={() => void apply()}
          >
            {modified ? "Remplacer mes changements" : "Mettre à jour"}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <Text>
          {`Version ${update.current} → ${update.available}${update.marketplaceName ? `, depuis ${update.marketplaceName}` : ""}. Le contenu du module est remplacé avec ses dépendances, en entier ou pas du tout ; ses données sont conservées.`}
        </Text>
        {busy ? <ProgressBar label={`Mise à jour de ${update.name}`} /> : null}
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
          <Alert tone="warning" title="Ce module est modifié sur place">
            La nouvelle version remplace vos changements. Pour les garder, choisissez « Garder ma version » : le module
            reste tel quel et la mise à jour reste proposée. Vous pouvez aussi publier vos changements en version
            supérieure, ou détacher le module.
          </Alert>
        ) : null}
        {changes.newAccesses.length > 0 ? (
          <Alert tone="warning" title="Cette version demande de nouveaux accès">
            <AccessList accesses={changes.newAccesses} />
          </Alert>
        ) : null}
        <section aria-label="Notes de version">
          <Stack gap="xs">
            <Text weight="strong">Notes de version</Text>
            {update.notes ? <Code block>{update.notes}</Code> : <Text>Aucune note pour cette version.</Text>}
          </Stack>
        </section>
        <Facts title="Pages ajoutées" items={changes.pagesAdded} count />
        <Facts title="Pages retirées" items={changes.pagesRemoved} count />
        <Facts title="Fonctions ajoutées" items={changes.functionsAdded} count />
        <Facts title="Fonctions retirées" items={changes.functionsRemoved} count />
        {unchanged ? <Text>Aucune page ni fonction ajoutée ou retirée.</Text> : null}
        {update.pinned ? <Text>Ce module est figé : il le restera, sur la nouvelle version.</Text> : null}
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
  const [deleteData, setDeleteData] = useState(false);
  const { busy, error, apply } = useApply(() => onConfirm(deleteData));
  const installed = module.origin !== null && !module.origin.detached;
  const verb = installed ? "Retirer" : "Supprimer";
  return (
    <Modal
      isOpen
      title={installed ? `Retirer ${module.name} de l’espace de travail` : `Supprimer ${module.name}`}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            Annuler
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
            ? "Ses pages, ses fonctions et ses services (avec leurs comptes) quittent l’espace de travail, sauf les services qu’un autre module utilise encore. Il pourra être importé de nouveau depuis son marketplace."
            : (module.published ?? []).length > 0
              ? "Ses pages, ses fonctions et ses services (avec leurs comptes) quittent l’espace de travail, sauf les services qu’un autre module utilise encore. Les versions déjà publiées restent sur leur marketplace ; ce qui n’a pas été publié ne se retrouvera que par l’historique de l’espace de travail."
              : "Ses pages, ses fonctions et ses services (avec leurs comptes) quittent l’espace de travail, sauf les services qu’un autre module utilise encore. Ce module n’existe qu’ici : il ne pourra être retrouvé que par l’historique de l’espace de travail."}
        </Text>
        {error ? (
          <Alert announce tone="danger">
            {error}
          </Alert>
        ) : null}
        <RadioButtonGroup
          label="Données enregistrées par ce module"
          value={deleteData ? "delete" : "keep"}
          isDisabled={busy}
          onChange={(value) => setDeleteData(value === "delete")}
        >
          <RadioButtonGroup.Option value="keep">
            Garder les données (elles resserviront si le module revient)
          </RadioButtonGroup.Option>
          <RadioButtonGroup.Option value="delete">Supprimer les données (définitif)</RadioButtonGroup.Option>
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
  const { busy, error, apply } = useApply(onConfirm);
  const accesses = catalogAccesses(module);
  return (
    <Modal
      isOpen
      size="lg"
      title={`Importer ${module.name} v${module.version}`}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            Annuler
          </Button>
          <Button variant="primary" isPending={busy} isDisabled={Boolean(module.blocked)} onPress={() => void apply()}>
            Importer
          </Button>
        </>
      }
    >
      <Stack gap="md">
        <Text>
          {`Depuis le marketplace ${marketplace.name}, dans cet espace de travail. Le module arrive en lecture seule et recevra les mises à jour de ce marketplace ; pour l’adapter, choisir « Modifier sur place… » dans sa fiche.`}
        </Text>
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
        {module.skill ? (
          <Text>{`Livre le skill ${module.skill}. Il rejoint les skills de l’espace, inactif ; un skill de ce nom déjà là est gardé tel quel.`}</Text>
        ) : null}
        <DependencySteps steps={module.dependencies ?? []} />
        <section aria-label="Accès demandés">
          <Stack gap="xs">
            <Text weight="strong">Accès demandés</Text>
            {accesses.length > 0 ? (
              <>
                <AccessList accesses={accesses} />
                {accesses.some((access) => access.kind === "client") ? (
                  <Text>Un client demandé reste à relier à un client de l’espace de travail avant de servir.</Text>
                ) : null}
              </>
            ) : (
              <Text>Ce module ne demande aucun accès.</Text>
            )}
          </Stack>
        </section>
        <Facts title="Pages" items={(module.pages ?? []).map((page) => page.title)} count />
        <Facts
          title="Fonctions"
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
    ? `La dernière version publiée n’a pas pu être lue : ${unread}`
    : published === undefined
      ? "Recherche de la dernière version publiée…"
      : published
        ? `Dernière version publiée : ${published}. La nouvelle doit être supérieure.`
        : "Pas encore publié sur ce marketplace.";

  return (
    <Modal
      isOpen
      title={`Publier ${module.name}`}
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        <>
          <Button onPress={onClose} isDisabled={busy}>
            Annuler
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            isDisabled={!target || !version.trim()}
            onPress={() => void apply()}
          >
            Publier
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {marketplaces.length === 0 ? (
          <Alert tone="info" action={{ label: "Ajouter un marketplace", onPress: onManage }}>
            Aucun marketplace n’est branché : ajoutez celui de votre équipe pour publier.
          </Alert>
        ) : (
          <Text>Alfred vérifie que tout compile et qu’aucun secret ni chemin de ce poste ne part, puis l’envoie.</Text>
        )}
        {error ? (
          <Alert announce tone="danger" title="La publication a échoué">
            {error}
            {problems.length > 0 ? (
              <Bullets
                label="Problèmes à corriger"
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
          label="Marketplace de destination"
          isRequired
          isDisabled={busy}
          value={target || null}
          options={marketplaces.map((marketplace) => ({ id: marketplace.id, label: marketplace.name }))}
          onChange={(id) => setTarget(id ?? "")}
        />
        <TextInput
          label="Version"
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
          label="Notes de version"
          description="Ce qui change pour ceux qui installeront ou mettront à jour. Pré-remplies avec les entrées du CHANGELOG.md du module plus récentes que la version publiée."
          isDisabled={busy}
          minRows={4}
          value={notes}
          onChange={(value) => {
            typedNotes.current = true;
            setNotes(value);
          }}
        />
        {info?.changedFiles && info.changedFiles.length > 0 ? (
          <section aria-label="Fichiers changés depuis la dernière publication">
            <Stack gap="xs">
              <Text weight="strong">{`Fichiers changés depuis la v${info.published ?? info.local} · ${info.changedFiles.length}`}</Text>
              <ChangedFiles files={info.changedFiles} label="Fichiers changés depuis la dernière publication" />
            </Stack>
          </section>
        ) : info?.publishedHere && !info.modified ? (
          <Text tone="muted">Aucun changement depuis la dernière publication.</Text>
        ) : info && !info.publishedHere ? (
          <Text tone="muted">Première publication sur ce marketplace.</Text>
        ) : null}
      </Stack>
    </Modal>
  );
}

/** État d’un module pendant une opération en lot. */
type RowState = { state: "waiting" | "running" | "done" | "failed"; message?: string };

const rowBadge: Record<RowState["state"], { label: string; tone: StatusTone }> = {
  waiting: { label: "En attente", tone: "pending" },
  running: { label: "En cours", tone: "info" },
  done: { label: "Terminé", tone: "success" },
  failed: { label: "Échec", tone: "danger" },
};

/** Une ligne d’un lot : le texte, puis son état une fois le lot lancé, puis le message d’échec. */
function BatchLine({ text, detail, row }: { text: string; detail?: ReactNode; row?: RowState }) {
  return (
    <Stack gap="xs">
      <Row gap="sm" wrap>
        <Text as="span">{text}</Text>
        {row ? <Badge tone={rowBadge[row.state].tone}>{rowBadge[row.state].label}</Badge> : null}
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
  const shown = files.length > 9 ? files.slice(0, 8) : files;
  const rest = files.slice(shown.length);
  const bullets = (list: string[]) => (
    <Bullets label={label} items={list.map((file) => ({ key: file, content: <Code>{file}</Code> }))} />
  );
  return (
    <>
      {bullets(shown)}
      {rest.length > 0 ? <Accordion title={`… et ${rest.length} autres`}>{bullets(rest)}</Accordion> : null}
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

const plural = (count: number, singular: string, pluralForm = `${singular}s`) =>
  `${count} ${count > 1 ? pluralForm : singular}`;

/**
 * « Tout mettre à jour » : d’abord le plan (après rafraîchissement des marketplaces), à confirmer ; puis l’état de
 * chaque module pendant la mise à jour, et son résultat, dans la même fenêtre.
 */
export function UpdateAllDialog({ onClose, onChanged }: { onClose: () => void; onChanged: () => Promise<void> }) {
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
      title="Tout mettre à jour"
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        batch.phase === "done" || nothing || loadError ? (
          <Button variant="primary" onPress={onClose}>
            Fermer
          </Button>
        ) : (
          <>
            <Button onPress={onClose} isDisabled={busy}>
              Annuler
            </Button>
            <Button variant="primary" isPending={busy} isDisabled={!plan || total === 0} onPress={() => void start()}>
              {total > 0 ? `Mettre à jour ${plural(total, "module")}` : "Mettre à jour"}
            </Button>
          </>
        )
      }
    >
      <Stack gap="md">
        {loadError ? (
          <Alert announce tone="danger" title="Vérification impossible">
            {loadError}
          </Alert>
        ) : null}
        {!plan && !loadError ? <ProgressBar label="Vérification des marketplaces" /> : null}
        {plan?.unreachable.map((marketplace) => (
          <Alert key={marketplace.marketplace} tone="warning" title={`${marketplace.name} injoignable`}>
            {`${marketplace.message} Ses modules ne sont pas vérifiés : réessayer plus tard.`}
          </Alert>
        ))}
        {nothing ? <Text>Tout est déjà à jour.</Text> : null}
        {batch.phase !== "ready" ? <ProgressBar label="Modules traités" value={batch.finished} max={total} /> : null}
        {batch.phase === "done" ? (
          <Alert announce tone={batch.failed > 0 ? "danger" : "success"}>
            {batch.failed > 0
              ? `${plural(total - batch.failed, "module")} mis à jour, ${plural(batch.failed, "échec")}. Un module en échec est resté tel quel.`
              : `${plural(total, "module")} mis à jour.`}
          </Alert>
        ) : null}
        {plan && total > 0 ? (
          <section aria-label="À mettre à jour">
            <Stack gap="xs">
              <Text weight="strong">{`À mettre à jour · ${total}`}</Text>
              <Text size="meta" tone="muted">
                Chaque module est remplacé avec ses dépendances, en entier ou pas du tout. Ses données sont conservées.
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
                            {`Avec ${item.dependencies
                              .map(
                                (step) =>
                                  `${step.name} v${step.version}${step.action === "install" ? " (nouveau)" : ""}`,
                              )
                              .join(", ")}`}
                          </Text>
                        ) : undefined
                      }
                    />
                  ),
                }))}
              />
            </Stack>
          </section>
        ) : null}
        {plan && plan.kept.length > 0 ? (
          <section aria-label="Gardés : modifiés sur place">
            <Stack gap="xs">
              <Text weight="strong">{`Gardés : modifiés sur place · ${plan.kept.length}`}</Text>
              <Text size="meta" tone="muted">
                Leurs changements ne sont jamais remplacés en lot. Ouvrez leur fiche pour remplacer vos changements ou
                garder votre version.
              </Text>
              <Bullets
                items={plan.kept.map((item) => ({
                  key: item.module,
                  content: (
                    <BatchLine
                      text={`${item.name} v${item.from}, v${item.to} disponible`}
                      detail={
                        item.files && item.files.length > 0 ? (
                          <ChangedFiles files={item.files} label={`Fichiers changés de ${item.name}`} />
                        ) : (
                          <Text size="meta" tone="muted">
                            {item.files
                              ? "Modification sur place autorisée, aucun fichier changé."
                              : "Fichiers changés inconnus : le contenu d’origine n’est plus lisible."}
                          </Text>
                        )
                      }
                    />
                  ),
                }))}
              />
            </Stack>
          </section>
        ) : null}
        {plan && plan.blocked.length > 0 ? (
          <section aria-label="Bloqués">
            <Stack gap="xs">
              <Text weight="strong">{`Bloqués · ${plan.blocked.length}`}</Text>
              <Bullets
                items={plan.blocked.map((item) => ({
                  key: item.module,
                  content: (
                    <BatchLine
                      text={`${item.name} v${item.from}, v${item.to} disponible`}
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
          </section>
        ) : null}
        {plan && plan.pinned.length > 0 ? (
          <Facts
            title="Figés, laissés de côté"
            items={plan.pinned.map((item) => `${item.name} v${item.from} (v${item.to} disponible)`)}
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
    if (!info.publishedHere) return "Jamais publié sur ce marketplace.";
    if (!info.modified) return `Publié en v${info.published ?? info.local}, inchangé depuis.`;
    return `Publié en v${info.published ?? info.local} · ${files ? plural(files.length, "fichier changé", "fichiers changés") : "changé depuis"}`;
  };

  return (
    <Modal
      isOpen
      size="lg"
      title="Publier des modules"
      isBusy={busy}
      onOpenChange={closeOn(onClose)}
      footer={
        batch.phase === "done" ? (
          <Button variant="primary" onPress={onClose}>
            Fermer
          </Button>
        ) : (
          <>
            <Button onPress={onClose} isDisabled={busy}>
              Annuler
            </Button>
            <Button variant="primary" isPending={busy} isDisabled={chosen.length === 0} onPress={() => void start()}>
              {chosen.length > 0 ? `Publier ${plural(chosen.length, "module")}` : "Publier"}
            </Button>
          </>
        )
      }
    >
      <Stack gap="md">
        {marketplaces.length === 0 ? (
          <Alert tone="info" action={{ label: "Ajouter un marketplace", onPress: onManage }}>
            Aucun marketplace n’est branché : ajoutez celui de votre équipe pour publier.
          </Alert>
        ) : (
          <Text>
            Chaque module part à la version proposée, avec les notes de son CHANGELOG.md, après les mêmes vérifications
            qu’une publication seule. Pour choisir une autre version, publiez-le depuis sa fiche.
          </Text>
        )}
        {stale ? (
          <Alert tone="warning" title="Marketplace non rafraîchi">
            {`${stale} Les versions proposées reposent sur le dernier état connu ; la publication revérifie.`}
          </Alert>
        ) : null}
        {loadError ? (
          <Alert announce tone="danger">
            {loadError}
          </Alert>
        ) : null}
        <Select
          label="Marketplace de destination"
          isRequired
          isDisabled={batch.phase !== "ready"}
          value={target || null}
          options={marketplaces.map((marketplace) => ({ id: marketplace.id, label: marketplace.name }))}
          onChange={(id) => setTarget(id ?? "")}
        />
        {target && !modules && !loadError ? <ProgressBar label="Lecture des modules publiables" /> : null}
        {batch.phase !== "ready" ? (
          <ProgressBar label="Modules publiés" value={batch.finished} max={chosen.length} />
        ) : null}
        {batch.phase === "done" ? (
          <Alert announce tone={batch.failed > 0 ? "danger" : "success"}>
            {batch.failed > 0
              ? `${plural(chosen.length - batch.failed, "module")} publié${chosen.length - batch.failed > 1 ? "s" : ""}, ${plural(batch.failed, "échec")}. Corrigez puis publiez-les depuis leur fiche pour voir le détail des problèmes.`
              : `${plural(chosen.length, "module")} publié${chosen.length > 1 ? "s" : ""}.`}
          </Alert>
        ) : null}
        {modules && batch.phase === "ready" ? (
          modules.length > 0 ? (
            <CheckboxGroup
              label="Modules à publier, dans l’ordre des dépendances"
              value={selected}
              onChange={setSelected}
            >
              {modules.map((info) => (
                <Checkbox key={info.module} value={info.module} description={describe(info)}>
                  {`${info.name} → v${info.version}`}
                </Checkbox>
              ))}
            </CheckboxGroup>
          ) : (
            <Text>Aucun module développé ici à publier.</Text>
          )
        ) : null}
        {batch.phase !== "ready" ? (
          <Bullets
            label="Publications"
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
