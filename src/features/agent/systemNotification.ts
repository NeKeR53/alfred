/**
 * Notification du système quand un agent termine un tour ou attend une réponse alors que la fenêtre d’Alfred n’est
 * pas au premier plan. Rien en mode navigateur : seule la fenêtre de l’application a le module de notifications
 * (`tauri-plugin-notification`, permission `notification:default`).
 */

import { inTauri } from "../../lib/native";
import { systemNotifications } from "./core";

/** La fenêtre est-elle au premier plan ? Une fenêtre réduite ou derrière une autre ne l’est pas. */
function windowInFront(): boolean {
  return document.visibilityState === "visible" && document.hasFocus();
}

let permission: Promise<boolean> | undefined;

async function allowed(system: Awaited<ReturnType<typeof systemNotifications>>) {
  permission ??= (async () => {
    const granted = await system.granted();
    if (granted) return true;
    if (granted === false) return false;
    return (await system.request()) === "granted";
  })().catch(() => false);
  return permission;
}

/** Montre une notification du système, sauf si la fenêtre est au premier plan ou hors de l’application. */
export async function notifySystem(title: string, body?: string): Promise<boolean> {
  if (!inTauri || windowInFront()) return false;
  try {
    const system = await systemNotifications();
    if (!(await allowed(system))) return false;
    await system.notify({ title, ...(body ? { body: body.slice(0, 240) } : {}) });
    return true;
  } catch {
    // Une notification refusée ou indisponible ne gêne pas la conversation.
    return false;
  }
}

/** Pour les tests : oublie la permission lue. */
export function resetSystemNotification() {
  permission = undefined;
}
