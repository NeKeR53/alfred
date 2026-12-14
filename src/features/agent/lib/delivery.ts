/**
 * Remise d’un message de l’utilisateur et horodatage court, montrés au bout de ses actions (`meta` de `ChatMessage`).
 *
 * - `sending` : la session s’ouvre ou reprend, le message part vers le harnais ;
 * - `received` : le harnais en a accusé réception, le modèle ne l’a pas encore pris ;
 * - `sent` : le modèle le traite ou l’a traité ;
 * - `failed` : il n’a pas pu être remis au harnais ;
 * - `cancelled` : arrêté avant que l’agent ne réponde.
 */
import { localDateTime } from "../../../i18n/format";

export type Delivery = { startedAt: number; status: "sending" | "received" | "sent" | "failed" | "cancelled" };

const dateTimeShort = localDateTime({ dateStyle: "short", timeStyle: "short" });

export function formatDateTimeShort(value: number): string {
  return dateTimeShort.format(value);
}

const LABELS: Record<Delivery["status"], string> = {
  sending: "Envoi en cours",
  received: "Reçu",
  sent: "Envoyé",
  failed: "Non envoyé",
  cancelled: "Interrompu",
};

export function deliveryLabel(status: Delivery["status"]): string {
  return LABELS[status];
}
