/**
 * Réglages des modèles secrets : la section « Modèles secrets » de Réglages → Modèles d’IA (ce que l’utilisateur
 * estampille secret), et la rubrique « Modèles d’IA » des réglages d’un module (le module secret ou non, son modèle
 * d’agent, ses fonctionnalités d’IA). Le cœur (`ai_secret.rs`) fait respecter la règle : ces écrans la montrent.
 */
import { useEffect } from "react";
import { Alert, type FormField, type Setting, type SettingsSection, useOpenForm } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { knownModels } from "../agent/harness";
import { ALL_PROVIDERS } from "../agent/harness/installed";
import type { Autonomy } from "../agent/harness/types";
import { PROVIDER_LABEL, type Provider } from "../agent/harness/types";
import { useModuleAgentConsents, widens } from "../agent/moduleAgent";
import { useModuleModels } from "../agent/moduleModel";
import { modelSummary } from "../agent/pageModel";
import type { ModelChoice } from "../agent/panel/agentPreferences";
import { useAgents } from "../agent/store";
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
function useSecretListing(): { listing?: SecretListing; error?: string; reload: () => void } {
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
    description: t.description,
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
  const imposed = useShell((state) => state.snapshot?.modules.find((candidate) => candidate.id === module)?.agent);
  const secret = entry?.secret ?? false;
  const allow =
    secret && listing ? (model: ModelChoice) => harnessSecret(listing.models, model.provider, model.model) : undefined;
  const publicChoice = Boolean(choice && allow && !allow(choice));
  const strings = useT();
  const t = strings.aiModels.secret.module;
  const rows: Setting[] = [secretRow(), ...(choiceRow && loaded ? [agentModelRow()] : []), ...useAutonomyRows(module)];

  function secretRow(): Setting {
    return {
      id: "secret",
      type: "switch",
      label: t.secretData,
      description: entry?.declared ? t.declared : t.stamped,
      value: secret,
      isDisabled: !entry || entry.declared,
      onChange: async (value) => {
        useSecrets.getState().apply(await setModuleSecret(module, value));
      },
    };
  }

  function agentModelRow(): Setting {
    const row = (choiceRow as AgentChoiceRow)(
      "agent-model",
      t.agents,
      publicChoice ? t.notSecret(modelSummary(choice as ModelChoice)) : t.agentsDescription,
      choice ?? null,
      (next) => useModuleModels.getState().save(module, next),
      t.sameAsPages,
      allow,
    );
    // Un modèle imposé par le module se voit, grisé : il passe devant ce choix.
    return imposed?.provider ? { ...row, description: strings.modules.moduleAgent.imposed, isDisabled: true } : row;
  }

  return {
    id: "module-ai",
    title: t.title,
    isLoading: !listing && !error,
    settings: rows,
    content:
      error || modelError ? (
        <Alert tone="danger" title={t.readFailed}>
          {error ?? modelError}
        </Alert>
      ) : undefined,
  };
}

/**
 * Autorisation de l’agent du module : le choix de l’utilisateur, ou celui qu’impose le module, grisé. Une
 * autorisation imposée plus large attend son accord : une ligne la présente, avec « Accepter » ; l’accord se retire.
 */
function useAutonomyRows(module: string): Setting[] {
  const t = useT();
  const a = t.modules.moduleAgent;
  const levels = t.agentSettings.autonomyLevels;
  const own = useModuleModels((state) => state.autonomies[module] ?? null);
  const loaded = useModuleModels((state) => module in state.autonomies);
  const fallback = useAgents((state) => state.defaults.autonomy);
  const wanted = useShell(
    (state) => state.snapshot?.modules.find((candidate) => candidate.id === module)?.agent?.autonomy,
  );
  const consented = useModuleAgentConsents((state) => state.consented[module]);
  const unread = a.notRead;
  useEffect(() => {
    if (wanted)
      void useModuleAgentConsents
        .getState()
        .load(module)
        .catch((failure) => notify({ title: unread, description: errorMessage(failure), tone: "error" }));
  }, [module, wanted, unread]);
  if (!loaded) return [];
  const label = (level: Autonomy) => (level === "workspace" ? a.workspace : levels[level].label);
  const base = own ?? fallback;
  const widening = Boolean(wanted && widens(wanted, base));
  const applied = Boolean(wanted && (!widening || consented === wanted));
  const failed = (failure: unknown) => notify({ title: a.notSaved, description: errorMessage(failure), tone: "error" });
  const rows: Setting[] = [
    {
      id: "agent-autonomy",
      type: "select",
      label: a.autonomy,
      description: applied ? a.imposed : a.autonomyHint,
      value: applied ? (wanted as string) : (own ?? "inherit"),
      isDisabled: applied,
      options: [
        { id: "inherit", label: `${a.likeAgent} (${label(fallback)})` },
        ...(["strict", "ask", "auto"] as const).map((level) => ({ id: level, label: label(level) })),
        ...(wanted === "workspace" ? [{ id: "workspace", label: label("workspace") }] : []),
      ],
      onChange: (id) => useModuleModels.getState().saveAutonomy(module, id === "inherit" ? null : (id as Autonomy)),
    },
  ];
  if (wanted && widening)
    rows.push({
      id: "agent-consent",
      type: "item",
      label: a.consentLabel,
      description: consented === wanted ? a.acceptedHint(label(wanted)) : a.consentHint(label(wanted)),
      actions: [
        consented === wanted
          ? {
              id: "revoke",
              label: a.revoke,
              onPress: () => useModuleAgentConsents.getState().revoke(module).catch(failed),
            }
          : {
              id: "accept",
              label: a.accept,
              primary: true,
              onPress: () => useModuleAgentConsents.getState().consent(module).catch(failed),
            },
      ],
    });
  return rows;
}
