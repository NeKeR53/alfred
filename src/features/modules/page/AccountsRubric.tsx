/**
 * Réglages › Comptes : les comptes et les clés, une ligne chacun, ceux à réparer d’abord. On essaie un compte sur sa
 * ligne, et une clé refusée ou absente se redonne juste dessous. Alfred ne montre jamais une clé gardée.
 *
 * Chemin de chargement :
 * - premier affichage : les comptes déjà connus du store des modules (`clients.list`, `vault.list`, lectures locales) ;
 * - arrière-plan : la relecture, à l’événement du cœur ;
 * - requêtes : aucun service n’est appelé avant un geste ; un essai par clic, sans retenir les autres lignes ;
 * - panne : un service muet le dit sur sa ligne ; une lecture en échec garde les comptes connus et le dit.
 */
import { Check, KeyRound, Link2, LogIn, Pencil, PlugZap, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import {
  type Action,
  Alert,
  Button,
  EmptyState,
  KeyForm,
  Modal,
  type Setting,
  type SettingsSection,
  Stack,
  Text,
} from "socle-ui";
import { messages, useT } from "../../../i18n";
import { localRelativeTime } from "../../../i18n/format";
import { errorMessage } from "../../../lib/errors";
import type { ModuleSummary } from "../../../lib/types";
import { listIcon } from "../../../shell/icons";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { AccountEditor, accountEditorHeading } from "../../clients/AccountEditor";
import { accountUsers, usageSentence } from "../../clients/accountPages";
import type { ClientInstanceItem, ClientItem } from "../../clients/api";
import { targetKey, useClients } from "../../clients/useClients";
import { saveVaultEntry, type VaultEntry } from "../../vault/api";
import { VaultEntryDialog } from "../../vault/VaultEntryDialog";
import { moduleTile } from "../moduleTile";
import { moduleActions, useModules } from "../store";
import { type Repair, type AccountRow as Row, rowsOf, troubleOf } from "./accountRows";
import { useOpenedList, windowsSection } from "./ModulesRubric";
import { useModulesPage } from "./open";

/** « aujourd’hui », « hier », « il y a 3 jours ». */
function daysAgo(iso: string): string {
  const day = (date: Date) => Math.floor((date.getTime() - date.getTimezoneOffset() * 60_000) / 86_400_000);
  return localRelativeTime({ numeric: "auto" }).format(day(new Date(iso)) - day(new Date()), "day");
}

type Checked = { text: string; tone: "success" | "danger" };

/** Essaie un compte ; le résultat se dit sur sa ligne. */
async function tryAccount({ client, instance }: Row): Promise<Checked & { refused?: string }> {
  const r = messages().rubrics.accounts;
  if (!client) return { text: "", tone: "success" };
  const result = await moduleActions.testAccount(client.id, client.simple ? undefined : instance?.id);
  if (result.ok) return { text: r.answers(Math.round(result.durationMs)), tone: "success" };
  const isRefused = result.reason === "refused" || result.reason === "forbidden";
  return {
    text: isRefused ? r.refused : result.reason === "unreachable" ? r.silent : result.message || r.silent,
    tone: "danger",
    ...(isRefused ? { refused: r.refused } : {}),
  };
}

/** Ce qu’un module dit de ce compte : où trouver la clé, quel compte utiliser. */
function helpOf(modules: ModuleSummary[] | undefined, client: ClientItem): string | undefined {
  for (const { key, module } of client.usedBy) {
    const needs = modules?.find((one) => one.id === module)?.clients;
    const help = needs?.find((need) => `${module}/${need.id}` === key)?.help;
    if (help) return help;
  }
  return undefined;
}

export function useAccountsRubric(): RubricView {
  const t = useT();
  const r = t.rubrics.accounts;
  const a = t.modules.accounts;
  const accounts = useModules((state) => state.accounts);
  const failure = useModules((state) => state.failures.accounts);
  const snapshot = useShell((state) => state.snapshot);
  const asked = useModulesPage((state) => state.accounts);
  const services = useClients();
  /** Dernier essai de cette visite, par ligne. */
  const [checked, setChecked] = useState<Record<string, Checked>>({});
  const [changing, setChanging] = useState<string>();
  const [editing, setEditing] = useState<{ client: ClientItem; instance?: ClientInstanceItem }>();
  const [vault, setVault] = useState<{ entry?: VaultEntry; accounts?: string[] }>();
  useOpenedList("accounts");

  const failed = (title: string) => (error: unknown) =>
    notify({ title, description: errorMessage(error), tone: "error" });
  const check = async (row: Row) => {
    const { refused, ...result } = await tryAccount(row);
    setChecked((current) => ({ ...current, [row.id]: result }));
    return refused;
  };
  const edit = (row: Row) =>
    row.client
      ? setEditing({ client: row.client, ...(row.instance ? { instance: row.instance } : {}) })
      : setVault(row.entry ? { entry: row.entry } : {});

  /** Plusieurs comptes peuvent se servir de la même clé : tous la perdent. */
  const give = (entry: VaultEntry) =>
    setVault({
      entry,
      accounts: (accounts ? rowsOf(accounts) : [])
        .filter((row) => row.client && row.entry?.id === entry.id)
        .map((row) => (row.detail ? `${row.label} ${row.detail}` : row.label)),
    });

  /** Garde la clé, puis essaie le compte : une clé refusée le dit sous le champ, et peut être corrigée aussitôt. */
  const keep = async (row: Row, value: string) => {
    if (!row.key) return;
    const { field, ...entry } = row.key;
    await saveVaultEntry({ ...entry, secrets: { [field]: value } });
    const status = row.instance?.status ?? row.client?.status;
    const refused = status === "ready" || status === "missingSecret" ? await check(row) : undefined;
    if (refused) throw new Error(refused);
    setChanging(undefined);
  };

  const target = ({ client, instance }: Row) =>
    client ? { client, ...(client.simple || !instance ? {} : { instance }) } : undefined;

  /** Ce qui répare un compte, sous sa ligne. */
  const repairOf = (row: Row, repair: Repair) => {
    const wanted = target(row);
    if (repair === "key")
      return (
        <KeyForm
          label={r.keyFor(row.detail ? `${row.label} ${row.detail}` : row.label)}
          placeholder={r.newKey}
          submitLabel={row.client ? r.keepAndTry : r.keep}
          autoFocus={changing === row.id}
          onSubmit={(value) => keep(row, value)}
          {...(changing === row.id ? { cancelLabel: t.common.cancel, onCancel: () => setChanging(undefined) } : {})}
        />
      );
    if (repair === "connect" && wanted) {
      const isWaiting = services.connecting === targetKey(wanted.client.id, wanted.instance?.id);
      return (
        <Button
          variant="primary"
          icon={listIcon(LogIn)}
          isPending={isWaiting}
          onPress={() => void services.connect(wanted)}
        >
          {t.clients.connectTo(row.label)}
        </Button>
      );
    }
    if (repair === "approve" && row.client) {
      const { client } = row;
      return (
        <Button variant="primary" icon={listIcon(Check)} onPress={() => void services.validate(client)}>
          {r.approve}
        </Button>
      );
    }
    return (
      <Button variant="primary" icon={listIcon(repair === "add" ? Plus : Pencil)} onPress={() => edit(row)}>
        {repair === "add" ? r.addAccount : r.complete}
      </Button>
    );
  };

  const actionsOf = (row: Row, repair: Repair | undefined): Action[] => {
    const { client, instance } = row;
    const wanted = target(row);
    const isReady = (instance?.status ?? client?.status) === "ready";
    const url = instance?.effectiveUrl ?? client?.baseUrl;
    return [
      ...(client && isReady && !repair
        ? [
            {
              id: "test",
              label: t.aiModels.test,
              icon: listIcon(PlugZap),
              primary: true,
              onPress: () => check(row).catch(failed(a.testFailed)),
            },
          ]
        : []),
      ...(repair
        ? []
        : [
            {
              id: "change",
              label: row.key ? r.changeKey : a.edit,
              icon: listIcon(Pencil),
              onPress: () => (row.key ? setChanging(changing === row.id ? undefined : row.id) : edit(row)),
            },
          ]),
      {
        id: "delete",
        label: t.common.delete,
        icon: listIcon(Trash2),
        danger: true,
        confirm: {
          title: a.deleteTitle(row.detail ? `${row.label} · ${row.detail}` : row.label),
          message: client
            ? a.deleteAccount
            : row.entry?.owner
              ? `${a.deleteKey} ${t.vault.skillLosesText}`
              : a.deleteKey,
          confirmLabel: t.common.delete,
        },
        onPress: () =>
          client
            ? moduleActions
                .deleteAccount(client.id, client.simple ? undefined : instance?.id)
                .catch(failed(a.accountNotDeleted))
            : row.entry
              ? moduleActions.deleteVault(row.entry.id).catch(failed(a.keyNotDeleted))
              : undefined,
      },
      // À réparer, « Modifier » prend la place de « Changer la clé » ; il ne double pas la réparation elle-même.
      ...((repair ? repair !== "edit" && repair !== "add" : row.key)
        ? [{ id: "edit", label: a.edit, ...(repair ? { icon: listIcon(Pencil) } : {}), onPress: () => edit(row) }]
        : []),
      ...(client && !client.simple && instance && !instance.default
        ? [{ id: "default", label: r.useByDefault, onPress: () => services.makeDefault(client, instance) }]
        : []),
      ...(wanted && (instance?.connected ?? client?.connected)
        ? [{ id: "disconnect", label: r.disconnect, onPress: () => services.disconnect(wanted) }]
        : []),
      // La clé d’un compte peut aller à un skill : la fenêtre dit d’abord ce que ce compte y perd.
      ...(client && row.entry && row.entry.kind !== "oauth2"
        ? [{ id: "give", label: r.giveToSkill, onPress: () => give(row.entry as VaultEntry) }]
        : []),
      ...(client && !client.simple && client.instances.length
        ? [{ id: "add", label: r.addAccount, onPress: () => setEditing({ client }) }]
        : []),
      ...(url && !repair ? [{ id: "copy", kind: "copy" as const, label: a.copyAddress, copyValue: url }] : []),
    ];
  };

  const rowOf = (row: Row): Setting => {
    const trouble = troubleOf(t, row);
    const last = row.instance?.lastTest;
    const status: Checked | undefined =
      checked[row.id] ??
      (last?.ok
        ? { text: r.verified(daysAgo(last.testedAt)), tone: "success" }
        : last && !trouble
          ? { text: last.reason === "unreachable" ? r.silent : last.message || r.silent, tone: "danger" }
          : undefined);
    const repair = trouble?.repair ?? (changing === row.id && row.key ? "key" : undefined);
    const modules = [...new Map((row.client?.usedBy ?? []).map((use) => [use.module, use.moduleName]))];
    return {
      id: row.id,
      type: "item",
      label: row.label,
      icon: listIcon(row.client ? Link2 : KeyRound),
      ...(row.detail ? { detail: row.detail } : {}),
      usedBy: modules.map(([id, label]) => ({ id, label, ...moduleTile(id, snapshot?.sections) })),
      ...(status && !trouble ? { status } : {}),
      ...(trouble?.error ? { error: trouble.error } : {}),
      ...(repair ? { below: repairOf(row, repair) } : {}),
      actions: actionsOf(row, trouble?.repair),
    };
  };

  // Le compte demandé d’abord (« client:jira » vaut pour chacun des siens), puis ceux à réparer.
  const isAsked = (row: Row) => asked !== null && (row.id === asked || row.id.startsWith(`${asked}#`));
  const rank = (row: Row) => (isAsked(row) ? 0 : troubleOf(t, row) ? 1 : 2);
  const rows = accounts ? rowsOf(accounts).sort((one, other) => rank(one) - rank(other)) : undefined;

  const add = {
    id: "add",
    label: t.rubrics.skills.add,
    icon: listIcon(Plus),
    primary: true,
    onPress: () => setVault({}),
  };
  const list: SettingsSection = rows?.length
    ? { id: "accounts", filterLabel: r.find, settings: rows.map(rowOf) }
    : rows
      ? {
          id: "accounts",
          content: (
            <EmptyState
              icon={<KeyRound aria-hidden="true" />}
              title={r.none}
              action={
                <Button variant="primary" icon={listIcon(Plus)} onPress={() => setVault({})}>
                  {r.addOne}
                </Button>
              }
            />
          ),
        }
      : { id: "accounts", isLoading: !failure, settings: [] };

  const windows = editing ? (
    <Modal
      isOpen
      size="md"
      {...accountEditorHeading(editing.client, editing.client.simple ? editing.client.instances[0] : editing.instance)}
      onOpenChange={(open) => {
        if (!open) setEditing(undefined);
      }}
    >
      <Stack gap={16}>
        <AccountEditor
          client={editing.client}
          initial={editing.instance}
          help={helpOf(snapshot?.modules, editing.client)}
          redirectUri={(services.overview ?? accounts?.clients)?.redirectUri ?? null}
          onCancel={() => setEditing(undefined)}
          onSaved={() => setEditing(undefined)}
        />
        {editing.instance && !editing.client.simple ? (
          <Text size="meta" tone="muted">
            {usageSentence(accountUsers(snapshot, editing.client.id, editing.instance.id))}
          </Text>
        ) : null}
      </Stack>
    </Modal>
  ) : vault ? (
    <VaultEntryDialog
      key={vault.entry?.id ?? "nouvelle"}
      {...(vault.entry ? { entry: vault.entry } : {})}
      {...(vault.accounts ? { accounts: vault.accounts } : {})}
      onClose={() => setVault(undefined)}
      onSaved={() => setVault(undefined)}
    />
  ) : null;

  return {
    actions: rows?.length ? [add] : [],
    sections: [
      ...(failure
        ? [
            {
              id: "failure",
              content: (
                <Alert
                  tone="danger"
                  title={r.unread}
                  action={{ label: t.common.retry, onPress: () => void useModules.getState().reload() }}
                >
                  {failure}
                </Alert>
              ),
            },
          ]
        : []),
      list,
      ...windowsSection(windows),
    ],
  };
}
