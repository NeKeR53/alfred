/**
 * La section « Modèles secrets » de Réglages › Modèles : ce que l’utilisateur estampille secret. Le cœur
 * (`ai_secret.rs`) fait respecter la règle ; cet écran la montre. La part d’un module est sur sa page
 * (`moduleAgentSection.tsx`).
 */
import { useEffect } from "react";
import { Alert, type FormField, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { knownModels } from "../agent/harness";
import { ALL_PROVIDERS } from "../agent/harness/installed";
import { PROVIDER_LABEL, type Provider } from "../agent/harness/types";
import { ANY_MODEL, followSecrets, modelLabel, type SecretListing, setSecretModel, useSecrets } from "./secret";

/** La liste partagée, lue à l’ouverture de l’écran ; la dernière valeur reste affichée pendant une relecture. */
export function useSecretListing(): { listing?: SecretListing; error?: string; reload: () => void } {
  const listing = useSecrets((state) => state.listing);
  const error = useSecrets((state) => state.error);
  const reload = () => useSecrets.getState().refresh();
  // Une lecture à l’ouverture ; `ai:secret` relit ensuite.
  // biome-ignore lint/correctness/useExhaustiveDependencies: une seule lecture à l’ouverture de l’écran.
  useEffect(() => {
    reload();
    return followSecrets();
  }, []);
  return { listing, error, reload };
}

/** Le modèle saisi, ou « tous » quand le champ est vide. */
const enteredModel = (value: unknown) => String(value ?? "").trim() || ANY_MODEL;

/**
 * Section « Modèles secrets » : les modèles par lesquels passent les données des modules secrets. Une ligne par
 * estampille, « Retirer » sur chacune ; « Ajouter… » ouvre une modale (harnais ou API, puis le modèle).
 */
export function useSecretModelsSection(): SettingsSection {
  const { listing, error } = useSecretListing();
  const openForm = useOpenForm();
  const t = useT().aiModels.secret;
  const apply = (work: Promise<SecretListing>, failure: string) =>
    void work
      .then((next) => useSecrets.getState().apply(next))
      .catch((reason) => notify({ title: failure, description: errorMessage(reason), tone: "error" }));

  const add = async () => {
    const kind = await openForm({
      title: t.addTitle,
      description: t.addDescription,
      submitLabel: t.continue,
      initialValues: { kind: "harness" },
      fields: [
        {
          name: "kind",
          type: "radio",
          label: t.kind,
          isRequired: true,
          options: [
            { value: "harness", label: t.kindAgent, description: t.kindAgentDescription },
            { value: "remote", label: t.kindApi, description: t.kindApiDescription },
          ],
        },
      ],
    });
    if (!kind) return;
    const model: FormField = {
      name: "model",
      type: "text",
      label: t.model,
      placeholder: t.modelPlaceholder,
      description: t.modelDescription,
    };
    if (kind.kind === "harness") {
      await openForm({
        title: t.agentTitle,
        description: t.agentDescription,
        submitLabel: t.add,
        initialValues: { provider: "opencode", model: "" },
        fields: [
          {
            name: "provider",
            type: "select",
            label: t.harness,
            isRequired: true,
            options: ALL_PROVIDERS.map((provider) => ({ id: provider, label: PROVIDER_LABEL[provider] })),
          },
          model,
        ],
        onSubmit: async (values) => {
          useSecrets.getState().apply(
            await setSecretModel({
              kind: "harness",
              provider: values.provider as Provider,
              model: enteredModel(values.model),
              secret: true,
            }),
          );
        },
      });
      return;
    }
    await openForm({
      title: t.apiTitle,
      description: t.apiDescription,
      submitLabel: t.add,
      initialValues: { baseUrl: "", model: "" },
      fields: [
        {
          name: "baseUrl",
          type: "url",
          label: t.address,
          isRequired: true,
          placeholder: "https://ia.entreprise.example/v1",
          autoComplete: "off",
          validate: (value) => (/^https?:\/\/\S+$/i.test(String(value ?? "").trim()) ? null : t.invalidAddress),
        },
        model,
      ] as FormField[],
      onSubmit: async (values) => {
        useSecrets.getState().apply(
          await setSecretModel({
            kind: "remote",
            baseUrl: String(values.baseUrl ?? "").trim(),
            model: enteredModel(values.model),
            secret: true,
          }),
        );
      },
    });
  };

  const rows: Setting[] = listing
    ? [
        {
          id: "local",
          type: "item",
          label: t.local,
          description: t.localDescription,
          tags: [{ label: t.tag, tone: "success" }],
        },
        ...(listing.service?.secret
          ? [
              {
                id: "service",
                type: "item",
                label: listing.service.name,
                description: t.serviceDescription,
                tags: [{ label: t.tag, tone: "success" }],
              } satisfies Setting,
            ]
          : []),
        ...listing.models.harness.map(
          (entry): Setting => ({
            id: `harness-${entry.provider}-${entry.model}`,
            type: "item",
            label: PROVIDER_LABEL[entry.provider] ?? entry.provider,
            description: t.agentRow(
              modelLabel(knownModels(entry.provider).find(({ id }) => id === entry.model)?.name ?? entry.model),
            ),
            tags: [{ label: t.tag, tone: "success" }],
            actions: [
              {
                id: "remove",
                label: t.remove,
                onPress: () =>
                  apply(
                    setSecretModel({ kind: "harness", provider: entry.provider, model: entry.model, secret: false }),
                    t.notRemoved,
                  ),
              },
            ],
          }),
        ),
        ...listing.models.remote.map(
          (entry): Setting => ({
            id: `remote-${entry.host}-${entry.model}`,
            type: "item",
            label: entry.host,
            description: t.apiRow(modelLabel(entry.model)),
            tags: [{ label: t.tag, tone: "success" }],
            actions: [
              {
                id: "remove",
                label: t.remove,
                onPress: () =>
                  apply(
                    setSecretModel({ kind: "remote", host: entry.host, model: entry.model, secret: false }),
                    t.notRemoved,
                  ),
              },
            ],
          }),
        ),
      ]
    : [];

  return {
    id: "secret",
    title: t.title,
    hint: t.description,
    statusColumn: true,
    isLoading: !listing && !error,
    actions: [{ id: "add", label: t.addAction, onPress: () => void add() }],
    settings: rows,
    content: error ? (
      <Alert tone="danger" title={t.readFailed}>
        {error}
      </Alert>
    ) : undefined,
  };
}
