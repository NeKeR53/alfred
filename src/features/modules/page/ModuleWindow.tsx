/**
 * Fenêtre d’un module proposé par un marketplace, pas encore installé : ce qu’il fait et ce qu’il apporte, sans lignes
 * « libellé : valeur ». En tête, son nom, son état, sa version et son marketplace, et « Installer ». Un module installé
 * s’ouvre sur sa page des Réglages.
 *
 * Chemin de chargement : tout vient du catalogue déjà lu par la liste ; la fenêtre ne lit rien et s’ouvre tout de suite.
 */
import { Modal, Stack, Text } from "socle-ui";
import { useT } from "../../../i18n";
import type { CatalogEntry } from "../../moduleStore/api";
import { shortList } from "../lists";

/** Une raison de ne pas pouvoir installer ce module, ou rien. */
export function cannotInstall(entry: CatalogEntry, reason: string): string | undefined {
  return entry.module.blocked ?? (entry.module.conflict || entry.module.error ? reason : undefined);
}

/** La fenêtre d’un module proposé. */
export function ModuleWindow({
  entry,
  onInstall,
  onClose,
}: {
  entry: CatalogEntry;
  onInstall: () => void;
  onClose: () => void;
}) {
  const t = useT();
  const l = t.modules.creator.list;
  const d = t.modules.creator.dashboard.content;
  const module = entry.module;
  const blocked = cannotInstall(entry, t.modules.installed.cannotInstall);
  const functions = module.functions?.length ?? 0;
  const automations = (module.schedules?.length ?? 0) + (module.webhooks?.length ?? 0);
  const brings = [
    functions ? d.functions(functions) : null,
    automations ? d.automations(automations) : null,
    module.skill || module.skills?.length
      ? d.skills(new Set([module.skill, ...(module.skills ?? [])].filter(Boolean)).size)
      : null,
  ].filter(Boolean);
  const pages = shortList(
    t.modules.creation.pages,
    (module.pages ?? []).map((page) => ({
      id: page.id,
      title: page.title,
      ...(page.description ? { subtitle: page.description } : {}),
    })),
  );
  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      size="md"
      title={module.name || module.id}
      status={
        module.error ? { label: l.states.unreadable, tone: "danger" } : { label: l.states.offered, tone: "neutral" }
      }
      description={[module.version ? `v${module.version}` : null, entry.marketplace.name, module.id]
        .filter(Boolean)
        .join(" · ")}
      actions={[
        {
          id: "install",
          label: l.installButton,
          primary: true,
          onPress: onInstall,
          ...(blocked ? { disabledReason: blocked } : {}),
        },
      ]}
    >
      <Stack gap={16}>
        {(module.error ?? module.blocked) ? <Text tone="danger">{module.error ?? module.blocked}</Text> : null}
        {module.description ? <Text>{module.description}</Text> : null}
        {brings.length ? (
          <Text size="meta" tone="muted">
            {brings.join(" · ")}
          </Text>
        ) : null}
        {pages ? (
          <Stack gap={8}>
            <Text as="h3" weight="strong">
              {t.modules.creation.pages}
            </Text>
            {pages}
          </Stack>
        ) : null}
      </Stack>
    </Modal>
  );
}
