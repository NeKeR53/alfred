/**
 * Réglages des modèles secrets : la section « Modèles secrets » de Réglages → Modèles d’IA (ce que l’utilisateur
 * estampille secret), et la rubrique « Modèles d’IA » des réglages d’un module (le module secret ou non, son modèle
 * d’agent, ses fonctionnalités d’IA). Le cœur (`ai_secret.rs`) fait respecter la règle : ces écrans la montrent.
 */
import { useEffect } from "react";
import { Alert, type FormField, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { notify } from "../../shell/notifications";
import { ALL_PROVIDERS } from "../agent/harness/installed";
import { PROVIDER_LABEL, type Provider } from "../agent/harness/types";
import { useModuleModels } from "../agent/moduleModel";
import { modelSummary } from "../agent/pageModel";
import type { ModelChoice } from "../agent/panel/agentPreferences";
import { errorMessage } from "./api";
import {
  ANY_MODEL,
  followSecrets,
  harnessSecret,
  modelLabel,
  type SecretListing,
  setModuleSecret,
  setSecretModel,
  useSecrets,
} from "./secret";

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
  const apply = (work: Promise<SecretListing>, failure: string) =>
    void work
      .then((next) => useSecrets.getState().apply(next))
      .catch((reason) => notify({ title: failure, description: errorMessage(reason), tone: "error" }));

  const add = async () => {
    const kind = await openForm({
      title: "Ajouter un modèle secret",
      description: "Les données des modules secrets pourront passer par lui. Les autres modèles restent publics.",
      submitLabel: "Continuer",
      initialValues: { kind: "harness" },
      fields: [
        {
          name: "kind",
          type: "radio",
          label: "Genre",
          isRequired: true,
          options: [
            { value: "harness", label: "Un agent", description: "Claude Code, Codex ou OpenCode, avec un modèle." },
            { value: "remote", label: "Une API", description: "Un service compatible OpenAI, par son adresse." },
          ],
        },
      ],
    });
    if (!kind) return;
    const model: FormField = {
      name: "model",
      type: "text",
      label: "Modèle",
      placeholder: "Vide : tous ses modèles",
      description: "Le nom exact du modèle, comme dans le choix du modèle. Vide : tous les modèles.",
    };
    if (kind.kind === "harness") {
      await openForm({
        title: "Agent secret",
        description:
          "Un agent sur son modèle par défaut n’est secret que si tous ses modèles le sont : le CLI peut changer ce défaut.",
        submitLabel: "Ajouter",
        initialValues: { provider: "opencode", model: "" },
        fields: [
          {
            name: "provider",
            type: "select",
            label: "Harnais",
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
      title: "API secrète",
      description: "Toute adresse de ce service compte, avec ou sans /v1.",
      submitLabel: "Ajouter",
      initialValues: { baseUrl: "", model: "" },
      fields: [
        {
          name: "baseUrl",
          type: "url",
          label: "Adresse",
          isRequired: true,
          placeholder: "https://ia.entreprise.example/v1",
          autoComplete: "off",
          validate: (value) =>
            /^https?:\/\/\S+$/i.test(String(value ?? "").trim()) ? null : "Saisissez une adresse web (https://…).",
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
          label: "Sur cet ordinateur",
          description: "Toujours secret : rien ne quitte l’ordinateur.",
          tags: [{ label: "Secret", tone: "success" }],
        },
        ...(listing.service?.secret
          ? [
              {
                id: "service",
                type: "item",
                label: listing.service.name,
                description: "Déclaré secret par votre entreprise, au déploiement d’Alfred.",
                tags: [{ label: "Secret", tone: "success" }],
              } satisfies Setting,
            ]
          : []),
        ...listing.models.harness.map(
          (entry): Setting => ({
            id: `harness-${entry.provider}-${entry.model}`,
            type: "item",
            label: PROVIDER_LABEL[entry.provider] ?? entry.provider,
            description: `Agent · ${modelLabel(entry.model)}`,
            tags: [{ label: "Secret", tone: "success" }],
            actions: [
              {
                id: "remove",
                label: "Retirer",
                onPress: () =>
                  apply(
                    setSecretModel({ kind: "harness", provider: entry.provider, model: entry.model, secret: false }),
                    "L’estampille n’a pas été retirée",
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
            description: `API · ${modelLabel(entry.model)}`,
            tags: [{ label: "Secret", tone: "success" }],
            actions: [
              {
                id: "remove",
                label: "Retirer",
                onPress: () =>
                  apply(
                    setSecretModel({ kind: "remote", host: entry.host, model: entry.model, secret: false }),
                    "L’estampille n’a pas été retirée",
                  ),
              },
            ],
          }),
        ),
      ]
    : [];

  return {
    id: "secret",
    title: "Modèles secrets",
    description: "Les données d’un module secret ne passent que par ces modèles. Les autres sont publics, par défaut.",
    statusColumn: true,
    isLoading: !listing && !error,
    actions: [{ id: "add", label: "Ajouter un modèle secret…", onPress: () => void add() }],
    settings: rows,
    content: error ? (
      <Alert tone="danger" title="Les modèles secrets n’ont pas pu être lus">
        {error}
      </Alert>
    ) : undefined,
  };
}

/** Une ligne de choix de harnais et de modèle, fournie par Réglages → Agent (mêmes menus, mêmes listes). */
export type AgentChoiceRow = (
  id: string,
  label: string,
  description: string,
  value: ModelChoice | null,
  onChange: (next: ModelChoice | null) => unknown,
  inherit?: string,
  allow?: (choice: ModelChoice) => boolean,
) => Setting;

/**
 * Rubrique « Modèles d’IA » des réglages d’un module : ses données secrètes ou non, puis le modèle de ses agents et
 * de ses appels au modèle. `choiceRow` vient des réglages des agents, pour les mêmes menus de modèles.
 */
export function useModuleAiSection(module: string, choiceRow: AgentChoiceRow | null): SettingsSection {
  const { listing, error } = useSecretListing();
  const choice = useModuleModels((state) => state.values[module]);
  const loaded = useModuleModels((state) => module in state.values);
  const modelError = useModuleModels((state) => state.errors[module]);
  useEffect(() => useModuleModels.getState().refresh(module), [module]);
  const entry = listing?.modules.find((item) => item.module === module);
  const secret = entry?.secret ?? false;
  const allow =
    secret && listing ? (model: ModelChoice) => harnessSecret(listing.models, model.provider, model.model) : undefined;
  const publicChoice = Boolean(choice && allow && !allow(choice));

  const rows: Setting[] = [
    {
      id: "secret",
      type: "switch",
      label: "Données secrètes",
      description: entry?.declared
        ? "Imposé par le module : ses données ne passent que par des modèles secrets."
        : "Ses données ne passent que par des modèles estampillés secrets.",
      value: secret,
      isDisabled: !entry || entry.declared,
      onChange: async (value) => {
        useSecrets.getState().apply(await setModuleSecret(module, value));
      },
    },
    ...(choiceRow && loaded
      ? [
          choiceRow(
            "agent-model",
            "Agents et appels",
            publicChoice
              ? `${modelSummary(choice as ModelChoice)} n’est pas secret : choisissez un modèle secret.`
              : "Pour ses pages agent et ses appels au modèle, en place de « Pages et fonctions ».",
            choice ?? null,
            (next) => useModuleModels.getState().save(module, next),
            "Comme les pages",
            allow,
          ),
        ]
      : []),
  ];

  return {
    id: "module-ai",
    title: "Modèles d’IA",
    description: secret
      ? "Module secret : seuls les modèles estampillés secrets sont proposés, et Alfred refuse les autres."
      : "Le modèle de ce module. Ses fonctionnalités d’IA se règlent dans Réglages → Modèles d’IA, « Par module ».",
    isLoading: !listing && !error,
    settings: rows,
    content:
      error || modelError ? (
        <Alert tone="danger" title="Les modèles d’IA du module n’ont pas pu être lus">
          {error ?? modelError}
        </Alert>
      ) : undefined,
  };
}
