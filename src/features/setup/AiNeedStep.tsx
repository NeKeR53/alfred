/**
 * Étape « modèle d’IA » de la configuration d’un module : une capacité qu’il déclare (`ai` de son `module.json`) et
 * qui ne tourne pas encore. Au choix : télécharger le modèle local, utiliser le service de l’éditeur du module, ou
 * son propre service (adresse, modèle, clé). Quand le service IA d’Alfred couvre la capacité, l’étape ne s’affiche
 * pas : il n’y a rien à demander.
 */
import { useState } from "react";
import { Alert, Button, PageSection, useOpenForm } from "socle-ui";
import { Row, Stack, Text } from "../../kit";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { choiceArgs, providerFields } from "../space/AiProvidersSection";
import { errorMessage } from "../vault/api";
import type { AiSetupStep } from "./api";

/** Commande de téléchargement du modèle local d’une capacité, quand Alfred en a un. */
const DOWNLOADS: Record<string, string> = {
  embeddings: "semantic.download",
  ocr: "ocr.download",
  decisions: "decisions.download",
};

/** Ce qui fait tourner la capacité, en une phrase. */
export function describeAiStep(step: AiSetupStep): string {
  if (step.state !== "ready") return "Rien ne la fait tourner pour l’instant.";
  switch (step.via) {
    case "service":
      return `${step.service ?? "Le service IA d’Alfred"} s’en charge (modèle ${step.model}).`;
    case "publisher":
      return `Le service de l’éditeur du module s’en charge (${step.host}, modèle ${step.model}).`;
    case "local":
      return "Le modèle de cet ordinateur s’en charge.";
    default:
      return step.provider === "local"
        ? "Le modèle de cet ordinateur s’en charge."
        : `Votre service s’en charge (${step.host}, modèle ${step.model}).`;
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

  const choose = async (mode: string, extra: Record<string, unknown> = {}) => {
    await invoke("ai.setModuleProvider", { module: step.module, capability: step.capability, mode, ...extra });
    onChanged();
  };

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

  const download = DOWNLOADS[step.capability];
  const own = () =>
    openForm({
      title: `${step.label} : votre service`,
      description: "Un service compatible OpenAI. Alfred l’essaie avant de l’enregistrer.",
      submitLabel: "Enregistrer",
      initialValues: { mode: "remote", baseUrl: step.choice.baseUrl, model: step.choice.model, key: "" },
      fields: providerFields({
        serviceName: null,
        localAvailable: false,
        hasKey: step.choice.hasKey,
        speech: step.capability === "speech",
      }).filter((field) => "name" in field && field.name !== "mode"),
      onSubmit: async (values) => {
        const args = choiceArgs({ ...values, mode: "remote" });
        const result = await invoke<{ ok: boolean; message: string }>("ai.testProvider", {
          capability: step.capability,
          module: step.module,
          mode: "remote",
          baseUrl: args.remote?.baseUrl,
          model: args.remote?.model,
          key: args.key,
        });
        if (!result.ok) throw new Error(result.message);
        await choose("remote", args);
        notify({ title: `${step.label} : votre service est enregistré`, tone: "success" });
      },
    });

  return (
    <PageSection
      title={step.label}
      description={step.help || `${moduleName} a besoin de ce modèle d’IA pour travailler à votre place.`}
    >
      <Stack gap="md">
        {step.state === "ready" ? (
          <Alert tone="success" title="Prêt">
            {describeAiStep(step)}
          </Alert>
        ) : (
          <Text tone="muted">Choisissez où le faire tourner. Vous pourrez changer ce choix dans Réglages.</Text>
        )}
        <Row gap="sm" wrap>
          {download ? (
            <Button
              isPending={busy === "local"}
              onPress={() =>
                void run("local", async () => {
                  await invoke(download);
                  await choose("local");
                  notify({ title: "Téléchargement lancé", description: "Il continue en arrière-plan.", tone: "info" });
                })
              }
            >
              {step.localReady ? "Utiliser le modèle de cet ordinateur" : "Télécharger le modèle sur cet ordinateur"}
            </Button>
          ) : null}
          {step.publisher ? (
            <Button isPending={busy === "publisher"} onPress={() => void run("publisher", () => choose("publisher"))}>
              {`Service de l’éditeur (${step.publisher.host})`}
            </Button>
          ) : null}
          <Button onPress={() => void own()}>Mon propre service…</Button>
        </Row>
      </Stack>
    </PageSection>
  );
}
