/**
 * Étape « modèle d’IA » de la configuration d’un module : une fonctionnalité qu’il déclare (`ai` de son
 * `module.json`). Le modèle recommandé par son éditeur se montre en clair, avec l’hôte où partent les données. Au
 * choix : le garder, suivre le réglage de la fonctionnalité, cet ordinateur, ou une API (la même modale que
 * Réglages → Modèles d’IA, section « Par module », où le choix se retrouve ensuite). Quand le service IA d’Alfred
 * couvre la fonctionnalité sans recommandation du module, l’étape ne s’affiche pas : il n’y a rien à demander.
 */
import { useState } from "react";
import { Alert, Button, PageSection, useOpenForm } from "socle-ui";
import { Row, Stack, Text } from "../../kit";
import { notify } from "../../shell/notifications";
import { downloadLocalModel, readLocalModels, setModuleProvider } from "../aiModels/api";
import { configureModule, describeRecommended } from "../aiModels/configure";
import { errorMessage } from "../vault/api";
import type { AiSetupStep } from "./api";

/** Ce qui fait tourner la fonctionnalité, en une phrase. */
export function describeAiStep(step: AiSetupStep): string {
  const here = step.model ? `${step.model}, sur cet ordinateur,` : "Le modèle de cet ordinateur";
  if (step.state !== "ready") return "Rien ne la fait tourner pour l’instant.";
  switch (step.via) {
    case "service":
      return `${step.service ?? "Le service IA d’Alfred"} s’en charge (modèle ${step.model}).`;
    case "recommended":
      return step.provider === "local"
        ? `${here} s’en charge, comme le recommande le module.`
        : `${step.model} chez ${step.host} s’en charge, comme le recommande le module.`;
    case "publisher":
      return `Le service de l’éditeur du module s’en charge (${step.host}, modèle ${step.model}).`;
    case "local":
      return `${here} s’en charge.`;
    default:
      return step.provider === "local"
        ? `${here} s’en charge.`
        : `Votre API s’en charge (${step.host}, modèle ${step.model}).`;
  }
}

export function AiNeedStep({
  step,
  moduleName,
  onChanged,
}: {
  step: AiSetupStep;
  moduleName: string;
  /** Relit la configuration après un choix. */
  onChanged: () => void;
}) {
  const openForm = useOpenForm();
  const [busy, setBusy] = useState<string>();

  const run = async (id: string, work: () => Promise<unknown>) => {
    setBusy(id);
    try {
      await work();
    } catch (failure) {
      notify({ title: "Le choix n’a pas été enregistré", description: errorMessage(failure), tone: "error" });
    } finally {
      setBusy(undefined);
    }
  };

  /**
   * Les modèles locaux de la fonctionnalité, lus à l’ouverture de la modale. Illisibles : la modale s’ouvre sans choix
   * local, et un message dit pourquoi.
   */
  const localModels = () =>
    readLocalModels()
      .then((models) => models.find((model) => model.capability === step.capability))
      .catch((failure: unknown) => {
        notify({
          title: "Les modèles de cet ordinateur n’ont pas pu être lus",
          description: errorMessage(failure),
          tone: "warning",
        });
        return undefined;
      });

  const configure = () =>
    run("configure", async () => {
      await configureModule(openForm, step, moduleName, await localModels());
      onChanged();
    });

  const downloadLocal = () =>
    run("local", async () => {
      const local = await localModels();
      const model = local?.wanted ?? local?.current ?? local?.options.find((option) => option.recommended)?.id;
      if (!model) throw new Error("Pas de modèle sur cet ordinateur pour cette fonctionnalité.");
      await setModuleProvider({ module: step.module, capability: step.capability, mode: "local" });
      await downloadLocalModel(step.capability, model);
      notify({ title: "Téléchargement lancé", description: "Il continue en arrière-plan.", tone: "info" });
      onChanged();
    });

  const recommended = describeRecommended(step);
  return (
    <PageSection
      title={step.label}
      description={step.help || `${moduleName} a besoin de ce modèle d’IA pour travailler à votre place.`}
    >
      <Stack gap="md">
        {step.recommended?.mode === "remote" && step.via === "recommended" ? (
          <Alert tone="info" title="Modèle recommandé par l’éditeur">
            {`Ce module utilise ${recommended}, recommandé par son éditeur : vos données y sont envoyées. Vous pouvez le remplacer par un modèle de cet ordinateur ou par votre API.`}
          </Alert>
        ) : step.state === "ready" ? (
          <Alert tone="success" title="Prêt">
            {describeAiStep(step)}
          </Alert>
        ) : (
          <Text tone="muted">
            {recommended && step.recommended && !step.recommended.usable
              ? `Le module recommande ${recommended}, mais il manque de quoi l’utiliser. Choisissez où le faire tourner.`
              : "Choisissez où le faire tourner. Vous retrouverez ce choix dans Réglages, Modèles d’IA."}
          </Text>
        )}
        <Row gap="sm" wrap>
          {step.localInstallable && !step.localReady && step.state !== "ready" ? (
            <Button isPending={busy === "local"} onPress={() => void downloadLocal()}>
              Télécharger le modèle sur cet ordinateur
            </Button>
          ) : null}
          <Button isPending={busy === "configure"} onPress={() => void configure()}>
            {step.state === "ready" ? "Changer…" : "Configurer…"}
          </Button>
        </Row>
      </Stack>
    </PageSection>
  );
}
