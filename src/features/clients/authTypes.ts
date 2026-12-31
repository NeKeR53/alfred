import { messages } from "../../i18n";
import type { VaultKind } from "../vault/api";
import type { AuthType, ClientMethod } from "./core";

/** Types d’authentification et l’entrée du coffre de chacun ; le libellé suit la langue en cours. */
export const AUTH_TYPES: ReadonlyArray<{ type: AuthType; readonly label: string; vaultKind?: VaultKind }> = (
  [
    { type: "none" },
    { type: "bearer", vaultKind: "token" },
    { type: "apiKey", vaultKind: "token" },
    { type: "basic", vaultKind: "basic" },
    { type: "oauth2", vaultKind: "oauth2" },
    { type: "clientCredentials", vaultKind: "clientCredentials" },
    { type: "session", vaultKind: "basic" },
    { type: "secretUrl", vaultKind: "token" },
  ] as const
).map((item: { type: AuthType; vaultKind?: VaultKind }) => ({
  ...item,
  get label() {
    return messages().clients.authTypes[item.type];
  },
}));

export function authTypeLabel(type: string): string {
  return AUTH_TYPES.find((item) => item.type === type)?.label ?? type;
}

export function methodLabel(method: ClientMethod): string {
  return method.label || authTypeLabel(method.type);
}
