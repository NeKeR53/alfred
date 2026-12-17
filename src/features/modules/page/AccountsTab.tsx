/**
 * Onglet Comptes et clés de la page Modules : les comptes des services et les entrées du coffre, en une seule liste,
 * pour tous les modules. Un compte se modifie par le parcours de configuration du module qui s’en sert ; une clé
 * seule, par sa fenêtre.
 */
import { Link2, Pencil, PlugZap, Plus, SquareArrowOutUpRight } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import {
  type Action,
  ListPage,
  type ListPageColumn,
  Modal,
  Stack,
  type StatusMap,
  type StatusTone,
  Text,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import { formatDate } from "../../../i18n/format";
import { notify } from "../../../shell/notifications";
import { authTypeLabel, type ClientInstanceItem, type ClientItem, type ClientUse } from "../../clients/api";
import { STATUS as ACCOUNT_STATUS } from "../../clients/useClients";
import { openOnboarding } from "../../setup/Onboarding";
import { type VaultEntry, vaultKindLabel } from "../../vault/api";
import { VaultEntryDialog } from "../../vault/VaultEntryDialog";
import { errorMessage } from "../api";
import { type Accounts, moduleActions, useModules } from "../store";
import { shortList } from "./InstalledTab";
import { openModules, useModulesPage } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;

type Item =
  | { kind: "account"; client: ClientItem; instance?: ClientInstanceItem }
  | { kind: "vault"; entry: VaultEntry };

interface Row {
  id: string;
  name: string;
  type: string;
  usedBy: string[];
  status: string;
  tested: string | null;
  item: Item;
  [key: string]: unknown;
}

/** État d’une entrée du coffre, sans jamais en montrer la valeur. */
export function vaultStatus(t: AlfredMessages, entry: VaultEntry): { label: string; tone: StatusTone } {
  const labels = t.modules.accounts.vault;
  if (entry.problem) return { label: labels.unreadable, tone: "danger" };
  if (entry.kind === "oauth2")
    return entry.connected
      ? { label: labels.connected, tone: "success" }
      : { label: labels.disconnected, tone: "neutral" };
  return entry.hasSecret ? { label: labels.saved, tone: "success" } : { label: labels.missing, tone: "pending" };
}

/** Date et heure courtes, dans la langue de l’app. */
const when = (iso: string) => formatDate(iso, { dateStyle: "short", timeStyle: "short" });

const moduleNames = (uses: ClientUse[]) => [...new Set(uses.map((use) => use.moduleName))];

/** Les comptes des services (un par compte), puis les entrées du coffre qu’aucun compte n’utilise. */
export function accountRows(t: AlfredMessages, accounts: Accounts): Row[] {
  const rows: Row[] = [];
  const usedSecrets = new Set<string>();
  for (const client of accounts.clients.clients) {
    if (client.auth?.secret) usedSecrets.add(client.auth.secret);
    for (const instance of client.instances) if (instance.secret) usedSecrets.add(instance.secret);
    const usedBy = moduleNames(client.usedBy);
    if (client.simple || client.instances.length === 0) {
      const instance = client.instances[0];
      rows.push({
        id: `client:${client.id}`,
        name: client.label || client.id,
        type: authTypeLabel(client.auth?.type ?? instance?.authType ?? "none"),
        usedBy,
        status: ACCOUNT_STATUS[client.status].label,
        tested: instance?.lastTest?.testedAt ?? null,
        item: { kind: "account", client, instance },
      });
      continue;
    }
    for (const instance of client.instances) {
      rows.push({
        id: `client:${client.id}#${instance.id}`,
        name: `${client.label || client.id} · ${instance.label || instance.id}`,
        type: authTypeLabel(instance.authType ?? "none"),
        usedBy,
        status: ACCOUNT_STATUS[instance.status].label,
        tested: instance.lastTest?.testedAt ?? null,
        item: { kind: "account", client, instance },
      });
    }
  }
  for (const entry of accounts.vault) {
    if (usedSecrets.has(entry.id)) continue;
    rows.push({
      id: `vault:${entry.id}`,
      name: entry.label,
      type: vaultKindLabel(entry.kind),
      usedBy: [],
      status: vaultStatus(t, entry).label,
      tested: null,
      item: { kind: "vault", entry },
    });
  }
  return rows;
}

/** États des lignes, par libellé : ceux des comptes, puis ceux des entrées du coffre. */
function statusMap(t: AlfredMessages): StatusMap {
  const vault = t.modules.accounts.vault;
  return {
    ...Object.fromEntries(Object.values(ACCOUNT_STATUS).map((status) => [status.label, status])),
    [vault.unreadable]: { label: vault.unreadable, tone: "danger" },
    [vault.connected]: { label: vault.connected, tone: "success" },
    [vault.disconnected]: { label: vault.disconnected, tone: "neutral" },
    [vault.saved]: { label: vault.saved, tone: "success" },
    [vault.missing]: { label: vault.missing, tone: "pending" },
  };
}

export function useAccountsTab(): { main: ReactNode; detail: ReactNode } {
  const t = useT();
  const STATUSES = statusMap(t);
  const a = t.modules.accounts;
  const accounts = useModules((state) => state.accounts);
  const error = useModules((state) => state.failures.accounts);
  const loading = useModules((state) => state.loading);
  const updatedAt = useModules((state) => state.updatedAt);
  const selected = useModulesPage((state) => state.accounts);
  const [editing, setEditing] = useState<{ entry?: VaultEntry } | null>(null);

  const rows = useMemo(() => (accounts ? accountRows(t, accounts) : undefined), [t, accounts]);
  const distinct = (values: string[]) => [...new Set(values)].sort().map((value) => ({ id: value, label: value }));
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: t.modules.marketplaces.name },
    { id: "type", label: t.modules.marketplaces.type },
    { id: "usedBy", label: a.usedBy, type: "tags", sortable: false },
    { id: "status", label: a.status, type: "status", statuses: STATUSES },
    { id: "tested", label: a.tested, type: "relative" },
  ];
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  const main = (
    <ListPage<Row>
      title={t.modules.tabs.accounts}
      description={a.description}
      storageId="modules/comptes"
      rows={rows}
      columns={columns}
      itemName={a.itemName}
      // Pas de pied qui compte : le nombre se voit dans le tableau (D-665).
      count={false}
      filters={[
        {
          id: "type",
          label: t.modules.marketplaces.type,
          allLabel: a.allTypes,
          options: distinct(rows?.map((row) => row.type) ?? []),
        },
        {
          id: "usedBy",
          label: a.module,
          allLabel: a.allModules,
          options: distinct(rows?.flatMap((row) => row.usedBy) ?? []),
        },
      ]}
      search={{ label: a.search }}
      selectedId={null}
      onSelect={(row) => {
        if (row) useModulesPage.setState({ accounts: row.id });
      }}
      onOpen={(row) => useModulesPage.setState({ accounts: row.id })}
      actions={[{ id: "add", label: a.addKey, icon: <Plus {...icon} />, primary: true, onPress: () => setEditing({}) }]}
      empty={{
        title: a.empty,
        description: a.emptyHint,
      }}
      isLoading={loading && rows !== undefined}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
    />
  );

  const row = rows?.find((candidate) => candidate.id === selected);
  const close = () => useModulesPage.setState({ accounts: null });

  const accountDetail = (client: ClientItem, instance: ClientInstanceItem | undefined, current: Row) => {
    const firstUse = client.usedBy[0];
    const url = instance?.effectiveUrl ?? client.baseUrl;
    const actions: Action[] = [
      {
        id: "test",
        label: a.test,
        primary: true,
        icon: <PlugZap {...icon} />,
        disabledReason: (instance?.status ?? client.status) === "ready" ? undefined : a.notReady,
        onPress: async () => {
          const result = await moduleActions.testAccount(client.id, client.simple ? undefined : instance?.id);
          notify({
            title: result.ok ? a.testOk : a.testFailed,
            description: result.message,
            tone: result.ok ? "success" : "error",
          });
        },
      },
      {
        id: "edit",
        label: a.edit,
        disabledReason: firstUse ? undefined : a.unused,
        onPress: () => {
          if (firstUse) openOnboarding(firstUse.module, "resume", firstUse.key);
        },
      },
      {
        id: "delete",
        label: a.delete,
        danger: true,
        confirm: {
          title: a.deleteTitle(current.name),
          message: a.deleteAccount,
          confirmLabel: t.common.delete,
        },
        onPress: () =>
          moduleActions
            .deleteAccount(client.id, client.simple ? undefined : instance?.id)
            .catch(failed(a.accountNotDeleted)),
      },
    ];
    const problem = instance?.problem ?? client.problem;
    const tested = instance?.lastTest;
    const secret = (instance?.hasSecret ?? client.hasSecret) ? a.inKeychain : a.none;
    const uses = shortList(
      a.usedBy,
      client.usedBy.map((use) => ({ id: use.key, title: use.moduleName, subtitle: use.label })),
      (item) => {
        const use = client.usedBy.find((candidate) => candidate.key === item.id);
        return use
          ? [
              {
                icon: <SquareArrowOutUpRight {...icon} />,
                label: a.openModule(use.moduleName),
                onPress: () => openModules({ module: use.module }),
              },
            ]
          : [];
      },
    );
    return (
      <Modal
        isOpen
        onOpenChange={(open) => {
          if (!open) close();
        }}
        size="md"
        title={current.name}
        status={STATUSES[current.status]}
        description={[current.type, secret].join(" · ")}
        actions={[
          ...actions,
          ...(url
            ? [{ id: "copy", label: a.copyAddress, icon: <Link2 {...icon} />, kind: "copy" as const, copyValue: url }]
            : []),
        ]}
        onActionError={(_action, failure) => failed(a.actionFailed)(failure)}
      >
        <Stack gap={16}>
          {/* Un problème se lit d’abord ; puis à quoi sert le compte, et son dernier test. */}
          {problem ? <Text tone="danger">{problem}</Text> : null}
          <Stack gap={8}>
            <Text as="h3" weight="strong">
              {a.usedBy}
            </Text>
            {uses ?? <Text tone="muted">{a.noModule}</Text>}
          </Stack>
          <Text size="meta" tone="muted">
            {[tested ? a.testedSentence(when(tested.testedAt), tested.message) : a.neverTested, url]
              .filter(Boolean)
              .join(" · ")}
          </Text>
        </Stack>
      </Modal>
    );
  };

  const vaultDetail = (entry: VaultEntry) => (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) close();
      }}
      size="md"
      title={entry.label}
      status={vaultStatus(t, entry)}
      description={[vaultKindLabel(entry.kind), entry.hasSecret ? a.inKeychain : a.none].join(" · ")}
      actions={[
        { id: "edit", label: a.edit, icon: <Pencil {...icon} />, primary: true, onPress: () => setEditing({ entry }) },
        {
          id: "delete",
          label: a.delete,
          danger: true,
          confirm: {
            title: a.deleteTitle(entry.label),
            message: a.deleteKey,
            confirmLabel: t.common.delete,
          },
          onPress: () => moduleActions.deleteVault(entry.id).catch(failed(a.keyNotDeleted)),
        },
      ]}
    >
      <Stack gap={12}>
        <Text size="meta" tone="muted">
          {[entry.id, ...Object.values(entry.meta), a.updatedSentence(when(entry.updatedAt))]
            .filter(Boolean)
            .join(" · ")}
        </Text>
        <Text tone="muted">{a.noModule}</Text>
      </Stack>
    </Modal>
  );

  // Un élément retiré quitte le choix : le panneau se ferme.
  const gone = selected !== null && rows !== undefined && !row;
  useEffect(() => {
    if (gone) useModulesPage.setState({ accounts: null });
  }, [gone]);

  // Rien de choisi : pas de fenêtre. Un élément pas encore lu n’ouvre rien.
  const opened =
    row?.item.kind === "account"
      ? accountDetail(row.item.client, row.item.instance, row)
      : row?.item.kind === "vault"
        ? vaultDetail(row.item.entry)
        : null;
  return {
    main: (
      <>
        {main}
        {editing ? null : opened}
        {editing ? (
          <VaultEntryDialog
            key={editing.entry?.id ?? "nouvelle"}
            entry={editing.entry}
            onClose={() => setEditing(null)}
            onSaved={(saved) => {
              setEditing(null);
              useModulesPage.setState({ accounts: `vault:${saved.id}` });
            }}
          />
        ) : null}
      </>
    ),
    detail: null,
  };
}
