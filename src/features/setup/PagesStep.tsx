/**
 * Étape « Pages » de l’onboarding : une case par page du module (cochée si elle est au menu), puis, pour chaque page
 * cochée, son emplacement dans le menu de gauche. L’emplacement proposé est dit en clair : sa place actuelle, ou, pour
 * une page à ajouter, en bas du menu.
 *
 * Rien ne s’enregistre avant « Continuer » : l’écran lit le menu affiché, sans requête.
 */
import { Checkbox, CheckboxGroup, PageSection, Select } from "socle-ui";
import { useT } from "../../i18n";
import { Stack } from "../../kit";
import type { Snapshot } from "../../lib/types";
import { useShortcutLabel } from "../../shell/shortcuts";
import { type PageDraft, placeAnchors, placeOf, TOP } from "./flow";

/** Où ranger chaque page cochée : la page du menu après laquelle la placer (`TOP` : en haut). */
export type Places = Record<string, string>;

/** Emplacement proposé d’une page : sa place actuelle, ou en bas du menu pour une page à ajouter. */
export const defaultPlace = (snapshot: Snapshot, draft: PageDraft) => placeOf(snapshot, draft.entry);

export function PagesStep({
  snapshot,
  drafts,
  places,
  disabled,
  onDrafts,
  onPlaces,
}: {
  snapshot: Snapshot;
  drafts: PageDraft[];
  places: Places;
  disabled: boolean;
  onDrafts: (drafts: PageDraft[]) => void;
  onPlaces: (places: Places) => void;
}) {
  const t = useT().setup.flow;
  const paletteKeys = useShortcutLabel("palette");
  const kept = drafts.filter((draft) => draft.checked);
  const labelOf = (id: string) => snapshot.sections.find((section) => section.id === id)?.label ?? id;
  const placeText = (place: string) => (place === TOP ? t.atTop : t.after(labelOf(place)));
  return (
    <Stack gap="lg">
      <PageSection title={t.pagesQuestion} description={t.pagesQuestionHint}>
        <CheckboxGroup
          label={t.proposed}
          hideLabel
          isDisabled={disabled}
          value={kept.map((draft) => draft.key)}
          onChange={(keys) => onDrafts(drafts.map((draft) => ({ ...draft, checked: keys.includes(draft.key) })))}
        >
          {drafts.map((draft) => {
            const description = [
              draft.templates[0]?.description,
              draft.templates.length > 1 ? t.tabs(draft.templates.map((item) => item.title).join(", ")) : "",
              draft.section.hiddenByDefault ? t.offMenuHint(paletteKeys) : "",
            ]
              .filter(Boolean)
              .join(" · ");
            return (
              <Checkbox key={draft.key} value={draft.key} description={description || undefined}>
                {draft.label || draft.section.label}
              </Checkbox>
            );
          })}
        </CheckboxGroup>
      </PageSection>
      {kept.length > 0 ? (
        <PageSection title={t.placesQuestion} description={t.placesHint}>
          <Stack gap="md">
            {kept.map((draft) => {
              const proposed = defaultPlace(snapshot, draft);
              const value = places[draft.key] ?? proposed;
              const options = [
                { id: TOP, label: t.atTop },
                ...placeAnchors(snapshot, draft.entry).map((section) => ({
                  id: section.id,
                  label: t.after(section.label),
                })),
              ].map((option) =>
                option.id === proposed ? { ...option, label: t.proposedPlace(option.label) } : option,
              );
              return (
                <Select
                  key={draft.key}
                  label={t.placeOf(draft.label || draft.section.label)}
                  description={t.proposedIs(placeText(proposed))}
                  isRequired
                  isDisabled={disabled}
                  options={options}
                  value={value}
                  onChange={(next) => {
                    if (typeof next === "string") onPlaces({ ...places, [draft.key]: next });
                  }}
                />
              );
            })}
          </Stack>
        </PageSection>
      ) : null}
    </Stack>
  );
}
