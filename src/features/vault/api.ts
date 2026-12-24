/** Commandes `vault.*` du backend (voir `src-tauri/src/vault.rs`). Aucune ne renvoie de valeur secrète. */
import { messages } from "../../i18n";
import { invoke } from "../../lib/native";

export type VaultKind = "token" | "basic" | "oauth2" | "clientCredentials";

export interface VaultEntry {
  id: string;
  label: string;
  kind: VaultKind;
  /** Champs non secrets : `username` (basic), `clientId` (oauth2, clientCredentials). */
  meta: Record<string, string>;
  updatedAt: string;
  /** Le secret saisi par l’utilisateur est présent dans le trousseau. */
  hasSecret: boolean;
  /** OAuth 2 seulement : des jetons ont été obtenus. */
  connected?: boolean;
  /** Le trousseau n’a pas pu être lu pour cette entrée. */
  problem?: string;
  /** Le skill à qui elle appartient : elle ne sert qu’à ses commandes. Absent : elle sert aux comptes. */
  owner?: VaultOwner;
}

export interface VaultOwner {
  kind: "skill";
  name: string;
  dir: string;
  /** Faux : le dossier du skill n’est plus là, ou un autre skill a pris sa place. */
  found: boolean;
}

/** Types d’entrées du coffre ; le libellé suit la langue en cours. */
export const VAULT_KINDS: ReadonlyArray<{ kind: VaultKind; readonly label: string }> = (
  ["token", "basic", "oauth2", "clientCredentials"] as const
).map((kind) => ({
  kind,
  get label() {
    return messages().vault.kinds[kind];
  },
}));

export function vaultKindLabel(kind: VaultKind): string {
  return VAULT_KINDS.find((item) => item.kind === kind)?.label ?? kind;
}

export interface VaultSaveInput {
  /** Absent à la création pour laisser le backend le déduire du libellé. */
  id?: string;
  label: string;
  kind: VaultKind;
  meta: Record<string, string>;
  /** Un champ absent ou vide conserve la valeur enregistrée. */
  secrets: Record<string, string>;
  /** Absent : le propriétaire ne change pas ; `null` : la clé n’appartient plus à un skill. */
  owner?: { kind: "skill"; dir: string } | null;
  /** L’utilisateur a vu à qui il retire la clé. */
  take?: boolean;
}

export const listVault = () => invoke<VaultEntry[]>("vault.list");
export const saveVaultEntry = (input: VaultSaveInput) => invoke<VaultEntry>("vault.save", { ...input });
export const deleteVaultEntry = (id: string) => invoke<null>("vault.delete", { id });

/** Même règle que le backend : minuscules, chiffres et tirets, 64 caractères au plus, sans tiret initial. */
export const ID_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;

/** Identifiant proposé à partir d’un libellé (« Jeton Jira » → « jeton-jira »). */
export function slugify(text: string): string {
  return text
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
}
