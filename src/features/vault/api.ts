/** Contrat de `vault` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */

export {
  deleteVaultEntry,
  ID_PATTERN,
  listVault,
  saveVaultEntry,
  VAULT_KINDS,
  type VaultEntry,
  type VaultKind,
  type VaultOwner,
  vaultKindLabel,
} from "./core";
