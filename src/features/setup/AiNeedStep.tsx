/**
 * Étape « modèle d’IA » de la configuration d’un module : une fonctionnalité qu’il déclare (`ai` de son
 * `module.json`). Le modèle recommandé par son éditeur se montre en clair, avec l’hôte où partent les données. Au
 * choix : le garder, suivre le réglage de la fonctionnalité, cet ordinateur, ou une API (la même modale que
 * Réglages → Modèles d’IA, section « Par module », où le choix se retrouve ensuite). Quand le service IA d’Alfred
 * couvre la fonctionnalité sans recommandation du module, l’étape ne s’affiche pas : il n’y a rien à demander.
 */
import { useState } from "react";
import { Alert, Button, PageSection, useOpenForm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { downloadLocalModel, readLocalModels, setModuleProvider } from "../aiModels/api";
import { configureModule, describeRecommended } from "../aiModels/configure";
import type { AiSetupStep } from "./api";

/** Ce qui fait tourner la fonctionnalité, en une phrase. */
export function describeAiStep(step: AiSetupStep): string {
  const t = messages().setup.ai;
  const here = step.model ? t.here(step.model) : t.hereDefault;
  if (step.state !== "ready") return t.nothing;
  switch (step.via) {
    case "service":
      return t.service(step.service ?? t.defaultService, String(step.model));
    case "recommended":
      return step.provider === "local"
        ? t.recommendedLocal(here)
        : t.recommendedRemote(String(step.model), String(step.host));
    case "publisher":
      return t.publisher(String(step.host), String(step.model));
    case "local":
      return t.local(here);
    default:
      return step.provider === "local" ? t.local(here) : t.api(String(step.host), String(step.model));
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
  const t = useT().setup.ai;

  const run = async (id: string, work: () => Promise<unknown>) => {
    setBusy(id);
    try {
      await work();
    } catch (failure) {
      notify({ title: t.notSaved, description: errorMessage(failure), tone: "error" });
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
          title: t.localUnreadable,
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
      if (!model) throw new Error(t.noLocalModel);
      await setModuleProvider({ module: step.module, capability: step.capability, mode: "local" });
      await downloadLocalModel(step.capability, model);
      notify({ title: t.downloadStarted, description: t.downloadHint, tone: "info" });
      onChanged();
    });

  const recommended = describeRecommended(step);
  return (
    <PageSection title={step.label} description={step.help || t.needHint(moduleName)}>
      <Stack gap="md">
        {step.recommended?.mode === "remote" && step.via === "recommended" ? (
          <Alert tone="info" title={t.recommendedTitle}>
            {t.recommendedText(recommended ?? "")}
          </Alert>
        ) : step.state === "ready" ? (
          <Alert tone="success" title={t.ready}>
            {describeAiStep(step)}
          </Alert>
        ) : (
          <Text tone="muted">
            {recommended && step.recommended && !step.recommended.usable ? t.missingWhat(recommended) : t.chooseWhere}
          </Text>
        )}
        <Row gap="sm" wrap>
          {step.localInstallable && !step.localReady && step.state !== "ready" ? (
            <Button isPending={busy === "local"} onPress={() => void downloadLocal()}>
              {t.downloadLocal}
            </Button>
          ) : null}
          <Button isPending={busy === "configure"} onPress={() => void configure()}>
            {step.state === "ready" ? t.change : t.configure}
          </Button>
        </Row>
      </Stack>
    </PageSection>
  );
}
