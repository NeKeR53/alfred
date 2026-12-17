/**
 * Droit de créer des modules, demandé par le cœur aux marketplaces (`creator_access.rs`) : il faut le droit d’écrire
 * dans l’un d’eux au moins. Le profil créateur ne vaut qu’avec ce droit ; il revient seul quand le droit revient.
 */
import type { AlfredMessages } from "../i18n";

export interface CreatorAccess {
  /** `null` : pas encore vérifié depuis le lancement. */
  allowed: boolean | null;
  /** Pourquoi le droit manque : aucun marketplace, refus de tous, ou au moins un sans réponse. */
  reason: "none" | "refused" | "unreachable" | null;
  /** Réponse de chaque marketplace, par identifiant. */
  marketplaces: Record<string, "writable" | "refused" | "unreachable">;
}

/** Pourquoi créer est bloqué, en une phrase ; `undefined` si ce ne l’est pas, ou si l’on ne sait pas encore. */
export function creationBlocked(access: CreatorAccess | null, t: AlfredMessages): string | undefined {
  if (access?.allowed !== false) return undefined;
  const m = t.settings.profile;
  if (access.reason === "none") return m.blockedNone;
  return access.reason === "refused" ? m.blockedRefused : m.blockedUnreachable;
}

/** Peut-on publier sur ce marketplace ? Oui tant que son serveur n’a pas dit le contraire : il tranchera à l’envoi. */
export function canWriteTo(access: CreatorAccess | null, marketplace: string): boolean {
  return (access?.marketplaces[marketplace] ?? "writable") === "writable";
}
