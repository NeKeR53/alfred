/** Contrat de `vault` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */

export {
  deleteVaultEntry,
  ID_PATTERN,
  listVault,
  saveVaultEntry,
  type VaultEntry,
  type VaultKind,
  type VaultOwner,
} from "./core";
export { VAULT_KINDS, vaultKindLabel } from "./kinds";
