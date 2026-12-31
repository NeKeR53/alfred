import { type AlfredMessages, messages } from "../../i18n";
import type { CatalogModule, ModuleAccess } from "./core";

/** Accès demandés par un module du catalogue, dans l’ordre où l’écran d’installation les présente. */
export function catalogAccesses(module: CatalogModule, t: AlfredMessages = messages()): ModuleAccess[] {
  const label = (text: string | undefined, id: string) => (text?.trim() ? text.trim() : id);
  return [
    // Un module `x-ajouts` lit les données du module `x` : c’est un accès comme un autre.
    ...(module.extends
      ? [
          {
            kind: "tables" as const,
            id: module.extends,
            label: t.modules.access.readsData(module.extends),
          },
        ]
      : []),
    ...(module.requires ?? []).map((requirement) => ({
      kind: "module" as const,
      id: requirement.module,
      label: t.modules.access.requires(
        requirement.module,
        requirement.minVersion
          ? t.modules.access.minVersion(
              requirement.minVersion,
              requirement.minVersion.trim().replace(/^v/, "").split(".")[0] ?? "",
            )
          : "",
      ),
    })),
    ...(module.clients ?? []).map((client) => ({
      kind: "client" as const,
      id: client.id,
      label: label(client.label, client.id),
    })),
    ...(module.tools ?? []).map((tool) => ({
      kind: "tool" as const,
      id: tool.id,
      label: label(tool.description, tool.id),
    })),
    ...(module.webhooks ?? []).map((webhook) => ({
      kind: "webhook" as const,
      id: webhook.id,
      label: label(webhook.description, webhook.id),
    })),
    ...(module.schedules ?? []).map((schedule) => {
      const cadence = schedule.everyMinutes
        ? ` (${t.modules.access.everyMinutes(schedule.everyMinutes)})`
        : schedule.everySeconds
          ? ` (${t.modules.access.everySeconds(schedule.everySeconds)})`
          : schedule.at
            ? ` (${t.modules.access.dailyAt(schedule.at)})`
            : "";
      return {
        kind: "schedule" as const,
        id: schedule.id,
        label: `${label(schedule.description, schedule.id)}${cadence}`,
      };
    }),
  ];
}
