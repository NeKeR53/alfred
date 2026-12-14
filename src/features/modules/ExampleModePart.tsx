/**
 * Interrupteur « Données d’exemple » de la fiche d’un module : ses pages s’affichent avec les réponses d’exemple de
 * ses fonctions de connecteur, sans compte et sans appeler aucun service (ses dépendances suivent quand il les
 * appelle). Le réglage reste sur ce poste, hors de l’espace.
 */
import { useState } from "react";
import { Toggle } from "socle-ui";
import { useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import type { ModuleSummary, Snapshot } from "../../lib/types";
import { inExampleMode, setExampleMode } from "../../shell/examples";
import { notify } from "../../shell/notifications";

/** Fonctions de connecteur du module et de ses dépendances, celles qui rendent un exemple dans ce mode. */
function connectors(snapshot: Snapshot, module: ModuleSummary) {
  const reached = new Set([module.id, ...module.requires.map((required) => required.module)]);
  return snapshot.functions.filter((fn) => reached.has(fn.module) && (fn.uses.clients ?? []).length > 0);
}

/** Le module a-t-il quelque chose à montrer en données d’exemple ? */
export function hasExampleMode(module: ModuleSummary, snapshot: Snapshot): boolean {
  return connectors(snapshot, module).length > 0 || module.clients.length > 0;
}

export function ExampleModePart({ module, snapshot }: { module: ModuleSummary; snapshot: Snapshot }) {
  const t = useT();
  const [saving, setSaving] = useState(false);
  if (!hasExampleMode(module, snapshot)) return null;
  const functions = connectors(snapshot, module);
  const on = inExampleMode(snapshot, module.id);
  const without = functions.filter((fn) => !fn.examples);
  return (
    <div data-part="examples">
      <Stack gap="sm">
        <Toggle
          isSelected={on}
          isDisabled={saving}
          onChange={(wanted) => {
            setSaving(true);
            setExampleMode(module.id, wanted)
              .catch((error: unknown) =>
                notify({
                  title: wanted ? t.modules.examples.notOn : t.modules.examples.notOff,
                  description: error instanceof Error ? error.message : String(error),
                  tone: "error",
                }),
              )
              .finally(() => setSaving(false));
          }}
        >
          {t.modules.examples.toggle}
        </Toggle>
        <Text size="meta" tone="muted">
          {t.modules.examples.hint}
        </Text>
        {without.length > 0 ? (
          <Text size="meta" tone="muted">
            {without.length === 1
              ? t.modules.examples.missingOne(without[0]?.id ?? "")
              : t.modules.examples.missingMany(without.length)}
          </Text>
        ) : null}
      </Stack>
    </div>
  );
}
