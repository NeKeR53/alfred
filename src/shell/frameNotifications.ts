/** Actions d’une notification demandée par une page. */

import { messages } from "../i18n";
import { errorMessage } from "../lib/errors";
import { AlfredError } from "../lib/native";
import { deskCore } from "./core/desk";
import type { FrameIdentity, Params } from "./frameIdentity";
import { frameServices } from "./frameServices";
import { namedPage, windowOptions } from "./frameTargets";
import { useMenuZones } from "./menuZones";
import { type NotificationAction, notify } from "./notifications";
import { useShell } from "./store";

const failed = (title: string) => (error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error" });

/**
 * Actions d’une notification (`shell.notify({ actions })`), deux au plus, vérifiées au moment de la notification :
 * ouvrir une page (avec une entrée de sa zone), ouvrir une fenêtre sur un élément, ou appeler une fonction du module.
 */
export function notificationActions(identity: FrameIdentity, raw: unknown): NotificationAction[] {
  if (raw === undefined || raw === null) return [];
  if (!Array.isArray(raw)) throw new AlfredError({ message: "Les actions d’une notification sont une liste." });
  if (raw.length > 2) throw new AlfredError({ message: "Une notification porte au plus deux actions." });
  return raw.map((item: Params) => {
    const label = String(item?.label ?? "").trim();
    if (!label) throw new AlfredError({ message: "Une action de notification a un libellé : « Journal »." });
    if (item.navigate) {
      const page = namedPage(identity, item.navigate);
      const entry = item.entry === undefined || item.entry === null ? undefined : String(item.entry);
      return {
        label,
        run: () => {
          if (!entry) return useShell.getState().openPage(page);
          // Le libellé de l’entrée est celui de la zone qui la porte, s’il est connu.
          const zones = useMenuZones.getState().zones;
          const zone = Object.keys(zones).find(
            (candidate) =>
              candidate.startsWith(`${identity.module}/`) &&
              zones[candidate].entries.some((known) => known.id === entry),
          );
          const known = zone ? zones[zone].entries.find((candidate) => candidate.id === entry) : undefined;
          useShell.getState().openEntry(page, { id: entry, label: known?.label ?? entry, zone: zone ?? page });
        },
      };
    }
    if (item.window && typeof item.window === "object") {
      const target = item.window as Params;
      const page = namedPage(identity, target.page);
      const options = windowOptions(target);
      return {
        label,
        run: () => void deskCore.openPageWindow(page, options).catch(failed(messages().shell.windowNotOpened)),
      };
    }
    if (item.function && typeof item.function === "object") {
      const call = item.function as Params;
      const name = String(call.id ?? "");
      const reference = name.includes("/") ? name : `${identity.module}/${name}`;
      if (reference.split("/")[0] !== identity.module)
        throw new AlfredError({ message: "Une notification n’appelle qu’une fonction de son propre module." });
      const input = call.input ?? {};
      return {
        label,
        run: () => {
          if (!frameServices.callFunction) return;
          void frameServices
            .callFunction(identity, reference, input)
            .catch(failed(messages().shell.page.actionFailed(label)));
        },
      };
    }
    throw new AlfredError({
      message: "Une action de notification ouvre une page (navigate), une fenêtre (window) ou appelle une fonction.",
    });
  });
}
