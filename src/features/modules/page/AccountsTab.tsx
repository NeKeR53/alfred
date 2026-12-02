/**
 * Onglet Comptes et clés de la page Modules : les comptes des services et les entrées du coffre, en une seule liste,
 * pour tous les modules. Un compte se modifie par le parcours de configuration du module qui s’en sert ; une clé
 * seule, par sa fenêtre.
 */
import { Copy, Pencil, PlugZap, Plus, SquareArrowOutUpRight } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import {
  type Action,
  type DetailSection,
  Drawer,
  ListPage,
  type ListPageColumn,
  type StatusMap,
  type StatusTone,
} from "socle-ui";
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
import { accountsSummary } from "./summary";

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
export function vaultStatus(entry: VaultEntry): { label: string; tone: StatusTone } {
  if (entry.problem) return { label: "Trousseau illisible", tone: "danger" };
  if (entry.kind === "oauth2")
    return entry.connected ? { label: "Connecté", tone: "success" } : { label: "Non connecté", tone: "neutral" };
  return entry.hasSecret
    ? { label: "Secret enregistré", tone: "success" }
    : { label: "Secret manquant", tone: "pending" };
}

const moduleNames = (uses: ClientUse[]) => [...new Set(uses.map((use) => use.moduleName))];

/** Les comptes des services (un par compte), puis les entrées du coffre qu’aucun compte n’utilise. */
export function accountRows(accounts: Accounts): Row[] {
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
      status: vaultStatus(entry).label,
      tested: null,
      item: { kind: "vault", entry },
    });
  }
  return rows;
}

const STATUSES: StatusMap = {
  ...Object.fromEntries(Object.values(ACCOUNT_STATUS).map((status) => [status.label, status])),
  "Trousseau illisible": { label: "Trousseau illisible", tone: "danger" },
  Connecté: { label: "Connecté", tone: "success" },
  "Non connecté": { label: "Non connecté", tone: "neutral" },
  "Secret enregistré": { label: "Secret enregistré", tone: "success" },
  "Secret manquant": { label: "Secret manquant", tone: "pending" },
};

export function useAccountsTab(): { main: ReactNode; detail: ReactNode } {
  const accounts = useModules((state) => state.accounts);
  const error = useModules((state) => state.failures.accounts);
  const loading = useModules((state) => state.loading);
  const updatedAt = useModules((state) => state.updatedAt);
  const selected = useModulesPage((state) => state.accounts);
  const [editing, setEditing] = useState<{ entry?: VaultEntry } | null>(null);

  const rows = useMemo(() => (accounts ? accountRows(accounts) : undefined), [accounts]);
  const distinct = (values: string[]) => [...new Set(values)].sort().map((value) => ({ id: value, label: value }));
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: "Nom" },
    { id: "type", label: "Type" },
    { id: "usedBy", label: "Utilisé par", type: "tags", sortable: false },
    { id: "status", label: "État", type: "status", statuses: STATUSES },
    { id: "tested", label: "Dernier test", type: "relative" },
  ];
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  const main = (
    <ListPage<Row>
      title="Comptes et clés"
      description="Le coffre et les comptes des services, pour tous les modules. Les secrets restent dans le trousseau de ce poste."
      storageId="modules/comptes"
      rows={rows}
      columns={columns}
      itemName={{ one: "compte ou clé", other: "comptes et clés" }}
      summary={rows ? accountsSummary(rows.map((row) => STATUSES[row.status]?.tone)) : undefined}
      filters={[
        {
          id: "type",
          label: "Type",
          allLabel: "Tous les types",
          options: distinct(rows?.map((row) => row.type) ?? []),
        },
        {
          id: "usedBy",
          label: "Module",
          allLabel: "Tous les modules",
          options: distinct(rows?.flatMap((row) => row.usedBy) ?? []),
        },
      ]}
      search={{ label: "les comptes et les clés" }}
      selectedId={selected}
      onSelect={(row) => useModulesPage.setState({ accounts: row?.id ?? null })}
      actions={[
        { id: "add", label: "Ajouter une clé", icon: <Plus {...icon} />, primary: true, onPress: () => setEditing({}) },
      ]}
      empty={{
        title: "Aucun compte ni clé",
        description: "Un module demande ses comptes pendant sa configuration. Une clé seule s’ajoute ici.",
      }}
      isLoading={loading && rows !== undefined}
      hasError={error !== undefined}
      onRetry={() => useModules.getState().reload()}
      updatedAt={updatedAt}
    />
  );

  const row = rows?.find((candidate) => candidate.id === selected);

  const accountDetail = (client: ClientItem, instance: ClientInstanceItem | undefined, current: Row) => {
    const firstUse = client.usedBy[0];
    const url = instance?.effectiveUrl ?? client.baseUrl;
    const actions: Action[] = [
      {
        id: "test",
        label: "Tester la connexion",
        icon: <PlugZap {...icon} />,
        disabledReason: (instance?.status ?? client.status) === "ready" ? undefined : "Le compte n’est pas prêt.",
        onPress: async () => {
          const result = await moduleActions.testAccount(client.id, client.simple ? undefined : instance?.id);
          notify({
            title: result.ok ? "Connexion réussie" : "La connexion a échoué",
            description: result.message,
            tone: result.ok ? "success" : "error",
          });
        },
      },
      {
        id: "edit",
        label: "Modifier…",
        disabledReason: firstUse ? undefined : "Aucun module ne s’en sert : rien à configurer.",
        onPress: () => {
          if (firstUse) openOnboarding(firstUse.module, "resume", firstUse.key);
        },
      },
      {
        id: "delete",
        label: "Supprimer…",
        danger: true,
        confirm: {
          title: `Supprimer « ${current.name} » ?`,
          message: "Le compte et son secret sont effacés de ce poste. Les modules qui s’en servent le redemanderont.",
          confirmLabel: "Supprimer",
        },
        onPress: () =>
          moduleActions
            .deleteAccount(client.id, client.simple ? undefined : instance?.id)
            .catch(failed("Le compte n’a pas été supprimé")),
      },
    ];
    const sections: DetailSection[] = [
      {
        id: "identity",
        title: "Identifiant",
        fields: [
          {
            id: "url",
            label: "Adresse",
            value: url,
            type: "url",
            ...(url
              ? {
                  action: {
                    type: "icon" as const,
                    icon: <Copy {...icon} />,
                    label: "Copier l’adresse",
                    onPress: () => void navigator.clipboard.writeText(url),
                  },
                }
              : {}),
          },
          { id: "method", label: "Méthode", value: current.type },
          {
            id: "secret",
            label: "Secret",
            value: (instance?.hasSecret ?? client.hasSecret) ? "Dans le trousseau de ce poste" : "Aucun",
          },
          { id: "problem", label: "Problème", value: instance?.problem ?? client.problem, hideEmpty: true },
        ],
      },
      {
        id: "uses",
        title: "Utilisé par",
        summary: client.usedBy.length ? String(client.usedBy.length) : undefined,
        empty: "Aucun module",
        content: shortList(
          "Utilisé par",
          client.usedBy.map((use) => ({ id: use.key, title: use.moduleName, subtitle: use.label })),
          (item) => {
            const use = client.usedBy.find((candidate) => candidate.key === item.id);
            return use
              ? [
                  {
                    icon: <SquareArrowOutUpRight {...icon} />,
                    label: `Ouvrir la fiche de ${use.moduleName}`,
                    onPress: () => openModules({ module: use.module }),
                  },
                ]
              : [];
          },
        ),
      },
      {
        id: "check",
        title: "Vérification",
        fields: [
          { id: "tested", label: "Dernier test", value: instance?.lastTest?.testedAt, type: "relative" },
          { id: "result", label: "Résultat", value: instance?.lastTest?.message },
        ],
      },
    ];
    return (
      <Drawer
        header={{
          title: current.name,
          subtitle: current.type,
          status: STATUSES[current.status],
          actions,
        }}
        sections={sections}
        onActionError={(_action, failure) => failed("L’action n’a pas abouti")(failure)}
      />
    );
  };

  const vaultDetail = (entry: VaultEntry) => (
    <Drawer
      header={{
        title: entry.label,
        subtitle: vaultKindLabel(entry.kind),
        status: vaultStatus(entry),
        actions: [
          { id: "edit", label: "Modifier…", icon: <Pencil {...icon} />, onPress: () => setEditing({ entry }) },
          {
            id: "delete",
            label: "Supprimer…",
            danger: true,
            confirm: {
              title: `Supprimer « ${entry.label} » ?`,
              message: "Son secret sera effacé du trousseau de ce poste. Cette suppression est définitive.",
              confirmLabel: "Supprimer",
            },
            onPress: () => moduleActions.deleteVault(entry.id).catch(failed("La clé n’a pas été supprimée")),
          },
        ],
      }}
      sections={[
        {
          id: "identity",
          title: "Identifiant",
          fields: [
            { id: "id", label: "Identifiant", value: entry.id, type: "code" },
            ...Object.entries(entry.meta).map(([key, value]) => ({ id: `meta:${key}`, label: key, value })),
            { id: "secret", label: "Secret", value: entry.hasSecret ? "Dans le trousseau de ce poste" : "Aucun" },
            { id: "updated", label: "Modifié", value: entry.updatedAt, type: "relative" },
          ],
        },
        { id: "uses", title: "Utilisé par", empty: "Aucun module" },
        { id: "check", title: "Vérification", empty: "Une clé seule ne se teste pas : un compte qui s’en sert, oui." },
      ]}
    />
  );

  const detail = (
    <>
      {row?.item.kind === "account" ? (
        accountDetail(row.item.client, row.item.instance, row)
      ) : row?.item.kind === "vault" ? (
        vaultDetail(row.item.entry)
      ) : (
        <Drawer
          isNotFound={Boolean(selected) && rows !== undefined}
          isLoading={Boolean(selected) && rows === undefined}
          emptyMessage="Sélectionnez un compte ou une clé pour voir sa fiche."
        />
      )}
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
  );
  return { main, detail };
}
