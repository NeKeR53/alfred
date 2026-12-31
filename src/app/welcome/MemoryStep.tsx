/**
 * Étape « Mémoire » de l’accueil : activée partout (le défaut, AP-131), seulement pour certains modules, ou coupée ;
 * puis le dossier et le modèle de la consolidation. Chaque choix s’applique tout de suite, comme dans Réglages ›
 * Mémoire, où tout se change ensuite (exclure un module, mettre en pause, oublier).
 */
import { type ReactNode, useEffect, useState } from "react";
import { Alert, Button, Checkbox, CheckboxGroup, Code, PageSection, RadioButtonGroup, Separator } from "socle-ui";
import { markMemoryAnnounced } from "../../features/memory/core";
import { describeMemoryModel } from "../../features/memory/describe";
import { useEditMemoryModel, useMemory } from "../../features/settings/MemorySettings";
import { useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { pickFolder } from "../../lib/native";
import { notify } from "../../shell/notifications";

type Choice = "off" | "all" | "some";

export function MemoryStep({ footer }: { footer: ReactNode }) {
  const t = useT();
  const { overview, model, setModel, error, update } = useMemory();
  const editModel = useEditMemoryModel(model, setModel);
  const settings = overview?.settings;
  // Un module secret n’est jamais noté : il n’y a rien à choisir.
  const sources = (overview?.sources ?? []).filter((source) => !source.secret);
  const chosen = sources.filter((source) => source.mode === "toujours").map((source) => source.id);
  const stored: Choice | null = !settings
    ? null
    : !overview?.general
      ? "off"
      : settings.enabled
        ? "all"
        : chosen.length > 0
          ? "some"
          : "off";
  // « Seulement certains modules » reste choisi tant qu’aucun module n’est coché.
  const [picked, setPicked] = useState<Choice | null>(null);
  const choice = picked === "some" && stored === "off" ? "some" : stored;

  // L’étape montre que la mémoire est activée, où elle range, et comment la couper : le message n’a plus à passer.
  const isNews = settings?.announced === false;
  useEffect(() => {
    if (isNews) markMemoryAnnounced();
  }, [isNews]);

  const apply = async (patches: Parameters<typeof update>[0][]) => {
    const attempt = async () => {
      for (const patch of patches) await update(patch);
    };
    await attempt().catch((failure) => {
      notify({ title: t.welcome.memoryNotSet, description: errorMessage(failure), tone: "error" });
    });
  };

  const choose = (next: Choice) => {
    setPicked(next);
    if (next === "all") return void apply([{ enabled: true, paused: false }]);
    // « Seulement certains modules » sans module coché reste désactivée jusqu’au premier coché.
    if (next === "off")
      return void apply([{ enabled: false }, ...chosen.map((module) => ({ module, mode: "herite" as const }))]);
    void apply([{ enabled: false, paused: false }]);
  };

  const pick = (ids: string[]) => {
    const added = ids.filter((id) => !chosen.includes(id)).map((module) => ({ module, mode: "toujours" as const }));
    const removed = chosen.filter((id) => !ids.includes(id)).map((module) => ({ module, mode: "herite" as const }));
    void apply([...added, ...removed]);
  };

  const chooseFolder = async () => {
    const path = await pickFolder(t.welcome.memoryFolderPick);
    if (path) await apply([{ folder: path }]);
  };

  return (
    <>
      <Stack gap="md">
        {error && !overview ? (
          <Alert announce tone="danger" title={t.welcome.memoryUnreadable}>
            {error}
          </Alert>
        ) : null}
        <RadioButtonGroup
          label={t.welcome.memoryChoice}
          value={choice}
          isDisabled={!settings}
          onChange={(value) => value && choose(value as Choice)}
        >
          <RadioButtonGroup.Option value="all" description={t.welcome.memoryAllDescription}>
            {t.welcome.memoryAll}
          </RadioButtonGroup.Option>
          <RadioButtonGroup.Option value="some" description={t.welcome.memorySomeDescription}>
            {t.welcome.memorySome}
          </RadioButtonGroup.Option>
          <RadioButtonGroup.Option value="off" description={t.welcome.memoryOffDescription}>
            {t.welcome.memoryOff}
          </RadioButtonGroup.Option>
        </RadioButtonGroup>
        {choice === "some" ? (
          <CheckboxGroup label={t.welcome.memoryModules} value={chosen} onChange={pick}>
            {sources.map((source) => (
              <Checkbox key={source.id} value={source.id}>
                {source.name}
              </Checkbox>
            ))}
          </CheckboxGroup>
        ) : null}
        <Text size="meta" tone="muted">
          {t.welcome.memoryLater}
        </Text>
        <Separator />
        <PageSection title={t.welcome.memoryFolder}>
          <Stack gap="xs">
            <Code>{overview?.folder ?? "…"}</Code>
            <Row>
              <Button size="sm" isDisabled={!overview} onPress={() => void chooseFolder()}>
                {t.welcome.changeFolder}
              </Button>
            </Row>
          </Stack>
        </PageSection>
        <Separator />
        <PageSection title={t.welcome.consolidation} hint={t.welcome.consolidationHint}>
          <Stack gap="xs">
            <Text>{describeMemoryModel(model)}</Text>
            <Row>
              <Button size="sm" onPress={() => void editModel()}>
                {t.welcome.chooseConsolidationModel}
              </Button>
            </Row>
          </Stack>
        </PageSection>
      </Stack>
      {footer}
    </>
  );
}
