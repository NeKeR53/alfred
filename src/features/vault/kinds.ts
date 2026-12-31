import { messages } from "../../i18n";
import type { VaultKind } from "./core";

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
