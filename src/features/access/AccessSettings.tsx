/**
 * Rubrique « Accès » des Réglages : ce que chaque module peut toucher, en un lieu. Un module, un trait, ses accès ; on
 * en retire un d’un clic, et « Annuler » le remet. Elle se relit seule à l’événement du cœur (`accesses.tsx`).
 */
import { AccessList, Alert, EmptyState, type SettingsSection, Stack } from "socle-ui";
import { useT } from "../../i18n";
import { useShell } from "../../shell/store";
import { LoadingRows } from "../space/SpaceSettings";
import { useAccesses } from "./accesses";

/** Rubrique « Accès ». Sans espace ouvert, une seule section le dit. */
export function useAccessSections(): SettingsSection[] {
  const isClosed = useShell((state) => state.snapshot === null);
  const { owners, failures } = useAccesses();
  const t = useT().access;
  if (isClosed)
    return [{ id: "none", content: <EmptyState title={t.noSpaceTitle} description={t.noSpaceDescription} /> }];
  return [
    {
      id: "access",
      content: (
        <Stack gap={16}>
          {failures.map(({ title, detail }) => (
            <Alert key={title} announce tone="danger" title={title}>
              {detail}
            </Alert>
          ))}
          {owners === undefined ? (
            <LoadingRows label={t.grantsLoading} />
          ) : owners.length > 0 ? (
            <AccessList label={t.list} owners={owners} />
          ) : failures.length === 0 ? (
            <EmptyState size="compact" title={t.none} />
          ) : null}
        </Stack>
      ),
    },
  ];
}
