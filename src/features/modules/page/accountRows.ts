/** Les lignes de Réglages › Comptes, et ce qui ne va pas sur chacune : la rubrique les montre, le menu les compte. */
import { type AlfredMessages, messages } from "../../../i18n";
import { AUTH_TYPES, type AuthType, type ClientInstanceItem, type ClientItem } from "../../clients/api";
import { STATUS } from "../../clients/useClients";
import { type VaultEntry, type VaultKind, vaultKindLabel } from "../../vault/api";
import type { Accounts } from "../store";

/** Un compte d’un service, ou une clé du coffre dont aucun service ne se sert : seule, ou celle d’un skill. */
export interface AccountRow {
  id: string;
  label: string;
  detail?: string;
  client?: ClientItem;
  instance?: ClientInstanceItem;
  /** La clé, telle que le coffre la connaît : jamais sa valeur. */
  entry?: VaultEntry;
  /** Où ranger une nouvelle clé, si une clé suffit à réparer ce compte. */
  key?: { id: string; label: string; kind: VaultKind; meta: Record<string, string>; field: string };
}

/** Le champ secret de chaque sorte de clé. */
const SECRET_FIELD: Record<VaultKind, string> = {
  token: "value",
  basic: "password",
  oauth2: "clientSecret",
  clientCredentials: "clientSecret",
};

/** Une clé seule suffit si le reste (l’identifiant) est déjà gardé. */
function keyOf(
  id: string | undefined,
  label: string,
  kind: VaultKind | undefined,
  entry: VaultEntry | undefined,
): AccountRow["key"] {
  if (!id || !kind || kind === "oauth2" || (kind !== "token" && !entry)) return undefined;
  return { id, label: entry?.label ?? label, kind, meta: entry?.meta ?? {}, field: SECRET_FIELD[kind] };
}

const kindOf = (type: AuthType | null | undefined) => AUTH_TYPES.find((one) => one.type === type)?.vaultKind;

export function rowsOf({ clients, vault }: Accounts): AccountRow[] {
  const used = new Set<string>();
  const entryOf = (id: string | undefined) => {
    if (id) used.add(id);
    return vault.find((entry) => entry.id === id);
  };
  const rows = clients.clients.flatMap((client): AccountRow[] => {
    const label = client.label || client.id;
    const rowOf = (instance: ClientInstanceItem | undefined): AccountRow => {
      const secret = instance?.secret ?? client.auth?.secret;
      const entry = entryOf(secret);
      const name = client.simple ? undefined : instance?.label || instance?.id;
      return {
        id: client.simple || !instance ? `client:${client.id}` : `client:${client.id}#${instance.id}`,
        label,
        ...(name ? { detail: name } : {}),
        client,
        ...(instance ? { instance } : {}),
        ...(entry ? { entry } : {}),
        key: keyOf(secret, name ? `${label} — ${name}` : label, kindOf(instance?.authType ?? client.auth?.type), entry),
      };
    };
    return client.simple || !client.instances.length ? [rowOf(client.instances[0])] : client.instances.map(rowOf);
  });
  const alone = vault
    .filter((entry) => !used.has(entry.id))
    .map(
      (entry): AccountRow => ({
        id: `vault:${entry.id}`,
        label: entry.label,
        detail: entry.owner ? messages().vault.ofSkill(entry.owner.name) : vaultKindLabel(entry.kind),
        entry,
        key: keyOf(entry.id, entry.label, entry.kind, entry),
      }),
    );
  return [...rows, ...alone];
}

export type Repair = "key" | "connect" | "approve" | "edit" | "add";

/** Combien de comptes et de clés attendent une réparation. */
export function accountsToFix(accounts: Accounts): number {
  const t = messages();
  return rowsOf(accounts).filter((row) => troubleOf(t, row)).length;
}

/** Ce qui ne va pas, en une phrase, et ce qui le répare. */
export function troubleOf(t: AlfredMessages, row: AccountRow): { error?: string; repair: Repair } | undefined {
  const r = t.rubrics.accounts;
  const { client, instance, entry } = row;
  if (!client)
    return entry?.problem
      ? { error: entry.problem, repair: "edit" }
      : entry?.owner && !entry.owner.found
        ? { error: t.vault.skillGone(entry.owner.name), repair: "edit" }
        : entry && !entry.hasSecret
          ? { error: r.keyMissing, repair: row.key ? "key" : "edit" }
          : undefined;
  const problem = instance?.problem ?? client.problem ?? undefined;
  switch (instance?.status ?? client.status) {
    case "noInstance":
      return { repair: "add" };
    case "missingSecret":
      return { error: problem ?? r.keyMissing, repair: row.key ? "key" : "edit" };
    case "toConnect":
      return { repair: "connect" };
    case "toValidate":
      return {
        error: client.validation?.everValidated ? t.clients.modifiedOutside : t.clients.createdOutside,
        repair: "approve",
      };
    case "invalid":
      return { error: problem ?? STATUS.invalid.label, repair: "edit" };
    default: {
      const last = instance?.lastTest;
      if (!last || last.ok || (last.reason !== "refused" && last.reason !== "forbidden")) return undefined;
      return {
        error: r.refused,
        repair: instance.authType === "oauth2" ? "connect" : row.key ? "key" : "edit",
      };
    }
  }
}
