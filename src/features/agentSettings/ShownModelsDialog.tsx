/** Choix des modèles affichés d’un harnais qui en a beaucoup : une recherche et une case par modèle. */
import { useState } from "react";
import { Button, Checkbox, EmptyState, Modal, SearchInput } from "socle-ui";
import { useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { Stack } from "../../kit";
import { effortLabel } from "../agent/effort";
import { type HarnessModel, PROVIDER_LABEL, type Provider } from "../agent/harness";
import { modelOptionLabel, type ShownModels } from "../agent/panel/agentPreferences";

export function ShownModelsDialog({
  provider,
  models,
  shownModels,
  onSave,
  onClose,
}: {
  provider: Provider;
  models: readonly HarnessModel[];
  shownModels: ShownModels;
  onSave: (next: ShownModels) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const t = useT().agentSettings.shownModels;
  const shown = shownModels[provider];
  const isShown = (id: string) => !shown || shown.includes(id);
  const search = query.trim().toLocaleLowerCase(intlLocale());
  const visible = models.filter((model) =>
    `${model.name} ${model.id}`.toLocaleLowerCase(intlLocale()).includes(search),
  );
  const setShown = (ids: string[] | undefined) => {
    const next = { ...shownModels };
    if (ids) next[provider] = ids;
    else delete next[provider];
    onSave(next);
  };
  const toggle = (id: string) => {
    const current = shown ?? models.map((model) => model.id);
    setShown(current.includes(id) ? current.filter((item) => item !== id) : [...current, id]);
  };
  const shownCount = models.filter(({ id }) => isShown(id)).length;
  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={t.title(PROVIDER_LABEL[provider])}
      description={t.description(shownCount, models.length)}
      footer={
        <ButtonsFor
          shown={Boolean(shown)}
          none={shownCount === 0}
          onAll={() => setShown(undefined)}
          onNone={() => setShown([])}
        />
      }
    >
      <Stack gap="md">
        <SearchInput label={t.search(PROVIDER_LABEL[provider])} onChange={(criteria) => setQuery(criteria.text)} />
        {visible.length ? (
          <Stack gap="sm">
            {visible.map((model) => (
              <Checkbox
                key={model.id}
                isSelected={isShown(model.id)}
                description={model.efforts.length ? model.efforts.map(effortLabel).join(" · ") : t.defaultReasoning}
                onChange={() => toggle(model.id)}
              >
                {modelOptionLabel(model)}
              </Checkbox>
            ))}
          </Stack>
        ) : (
          <EmptyState size="compact" title={t.emptyTitle} description={t.emptyDescription} />
        )}
      </Stack>
    </Modal>
  );
}

function ButtonsFor({
  shown,
  none,
  onAll,
  onNone,
}: {
  shown: boolean;
  none: boolean;
  onAll: () => void;
  onNone: () => void;
}) {
  const t = useT().agentSettings.shownModels;
  return (
    <>
      <Button isDisabled={!shown} onPress={onAll}>
        {t.showAll}
      </Button>
      <Button isDisabled={none} onPress={onNone}>
        {t.hideAll}
      </Button>
    </>
  );
}
