/**
 * Étape « Mémoire » de l’accueil : pas de mémoire (le défaut), activée partout, ou seulement pour certains modules ;
 * puis le dossier et le modèle de la consolidation. Chaque choix s’applique tout de suite, comme dans Réglages ›
 * Mémoire, où tout se change ensuite (exclure un module, mettre en pause, oublier).
 */
import { type ReactNode, useState } from "react";
import { Alert, Button, Checkbox, CheckboxGroup, Code, PageSection, RadioButtonGroup, Separator } from "socle-ui";
import { describeMemoryModel } from "../../features/memory/api";
import { useEditMemoryModel, useMemory } from "../../features/memory/MemorySettings";
import { Row, Stack, Text } from "../../kit";
import { pickFolder } from "../../lib/native";
import { notify } from "../notifications";

type Choice = "off" | "all" | "some";

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function MemoryStep({ footer }: { footer: ReactNode }) {
  const { overview, model, setModel, error, update } = useMemory();
  const editModel = useEditMemoryModel(model, setModel);
  const settings = overview?.settings;
  const sources = overview?.sources ?? [];
  const chosen = sources.filter((source) => source.mode === "toujours").map((source) => source.id);
  const stored: Choice | null = !settings ? null : settings.enabled ? "all" : chosen.length > 0 ? "some" : "off";
  // « Seulement certains modules » reste choisi tant qu’aucun module n’est coché.
  const [picked, setPicked] = useState<Choice | null>(null);
  const choice = picked === "some" && stored === "off" ? "some" : stored;

  const apply = async (patches: Parameters<typeof update>[0][]) => {
    try {
      for (const patch of patches) await update(patch);
    } catch (failure) {
      notify({ title: "La mémoire n’a pas été réglée", description: errorMessage(failure), tone: "error" });
    }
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
    const path = await pickFolder("Dossier de la mémoire");
    if (path) await apply([{ folder: path }]);
  };

  return (
    <>
      <Stack gap="md">
        {error && !overview ? (
          <Alert announce tone="danger" title="La mémoire n’a pas pu être lue">
            {error}
          </Alert>
        ) : null}
        <RadioButtonGroup
          label="Ce que je garde en mémoire"
          value={choice}
          isDisabled={!settings}
          onChange={(value) => value && choose(value as Choice)}
        >
          <RadioButtonGroup.Option value="off" description="Rien n’est noté. Vous pourrez l’activer plus tard.">
            Pas de mémoire
          </RadioButtonGroup.Option>
          <RadioButtonGroup.Option
            value="all"
            description="Je note ce que font tous les modules : réunions, comptes rendus, documents."
          >
            Activée partout
          </RadioButtonGroup.Option>
          <RadioButtonGroup.Option value="some" description="Seulement les modules que vous cochez.">
            Seulement certains modules
          </RadioButtonGroup.Option>
        </RadioButtonGroup>
        {choice === "some" ? (
          <CheckboxGroup label="Modules à mémoriser" value={chosen} onChange={pick}>
            {sources.map((source) => (
              <Checkbox key={source.id} value={source.id}>
                {source.name}
              </Checkbox>
            ))}
          </CheckboxGroup>
        ) : null}
        <Text size="meta" tone="muted">
          Vous pourrez exclure un module, mettre la mémoire en pause ou tout oublier dans Réglages › Mémoire.
        </Text>
        <Separator />
        <PageSection title="Dossier" description="Des fichiers texte à vous, que vous pouvez lire et modifier.">
          <Stack gap="xs">
            <Code>{overview?.folder ?? "…"}</Code>
            <Row>
              <Button size="sm" isDisabled={!overview} onPress={() => void chooseFolder()}>
                Changer de dossier…
              </Button>
            </Row>
          </Stack>
        </PageSection>
        <Separator />
        <PageSection
          title="Consolidation"
          description="Une fois par jour, je range les journées passées : synthèses, décisions, actions et fiches."
        >
          <Stack gap="xs">
            <Text>{describeMemoryModel(model)}</Text>
            <Row>
              <Button size="sm" onPress={() => void editModel()}>
                Choisir le modèle de consolidation…
              </Button>
            </Row>
          </Stack>
        </PageSection>
      </Stack>
      {footer}
    </>
  );
}
