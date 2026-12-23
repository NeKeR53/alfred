/**
 * Réglages › Modèles › Répondre : Claude Code, Codex et OpenCode, puis le modèle de chaque usage. Un harnais prêt montre
 * ses modèles proposés et s’il lit les données secrètes ; sinon, la seule chose à faire.
 *
 * Chargement : le dernier état connu de chaque harnais s’affiche ; `agents.probe` puis `agents.models` le complètent, un
 * harnais à la fois. Un harnais muet n’arrête pas les deux autres.
 */
import { RefreshCw } from "lucide-react";
import { useState } from "react";
import {
  Button,
  CheckTiles,
  type Hue,
  type ProgramCard,
  ProgramCards,
  type SettingsSection,
  Skeleton,
  Text,
  Toggle,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { openExternal } from "../../lib/native";
import { notify } from "../../shell/notifications";
import type { RubricView } from "../../shell/types";
import { effortLabel } from "../agent/effort";
import { ALL_PROVIDERS, checkHarnesses, PROVIDER_LABEL, type Provider, useHarnesses } from "../agent/harness";
import type { Probe } from "../agent/harness/installed";
import {
  type ModelChoice,
  modelOptionLabel,
  shownModelsOf,
  useAgentPreferences,
  usePreferences,
} from "../agent/panel/agentPreferences";
import { ANY_MODEL, setSecretModel, useSecrets } from "../aiModels/secret";
import { useSecretModelsSection } from "../aiModels/secretSettings";
import { useAgentDefaults } from "./defaults";
import { choiceRowOf, effortPart, modelPart, useHarnessCatalog } from "./modelChoice";
import { ShownModelsDialog } from "./ShownModelsDialog";

/** Au-delà, les modèles d’un harnais se choisissent dans une fenêtre avec recherche. */
const MAX_TILES = 12;

/** Ce que l’utilisateur fait hors d’Alfred : prendre le programme, puis s’y connecter dans un terminal. */
const PROGRAMS: Record<Provider, { site: string; login: string; hue: Hue; letter: string }> = {
  claude: {
    site: "https://claude.com/product/claude-code",
    login: "claude auth login",
    hue: "orange",
    letter: "C",
  },
  codex: { site: "https://developers.openai.com/codex/cli", login: "codex login", hue: "steel", letter: "X" },
  opencode: { site: "https://opencode.ai", login: "opencode auth login", hue: "violet", letter: "O" },
};

/** Le numéro seul : « codex-cli 0.169.0 » ou « 2.1.3 (Claude Code) » donnent « 0.169.0 » et « 2.1.3 ». */
export function versionNumber(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  return raw.match(/\d+(?:\.\d+)+(?:[-+][\w.]+)?/)?.[0] ?? raw.trim();
}

/** Ce que dit la dernière vérification ; pendant une nouvelle, celle d’avant reste affichée. */
function stateOf(probe: Probe | undefined): Pick<ProgramCard, "state" | "version"> {
  const known = probe?.status === "loading" ? probe.known : probe;
  if (!known || known.status === "loading") return { state: "checking" };
  if (known.status === "error") return { state: "unreachable" };
  if (!known.value.installed) return { state: "missing" };
  if (known.value.loggedIn === false) return { state: "setup" };
  return { state: "ready", version: versionNumber(known.value.version) };
}

/** Une action hors d’une ligne de réglage : son échec se dit ici. */
const run = (work: Promise<unknown>) =>
  void work.catch((error) =>
    notify({ title: messages().agentSettings.notSaved, description: errorMessage(error), tone: "error" }),
  );

export function useAnswerTab(): RubricView {
  const { defaults, save } = useAgentDefaults();
  const probes = useHarnesses((state) => state.probes);
  const harness = useHarnessCatalog();
  const { installed, loadModels, catalog, errorOf } = harness;
  const preferences = usePreferences();
  const savePreference = useAgentPreferences((state) => state.save);
  const secret = useSecretModelsSection();
  const secrets = useSecrets((state) => state.listing);
  const [choosing, setChoosing] = useState<Provider>();
  const t = useT();
  const a = t.agentSettings;

  /** Vérifier un harnais relit aussi ses modèles. */
  const check = async () => {
    await checkHarnesses();
    for (const provider of installed ?? []) loadModels(provider);
  };

  /** Ses modèles proposés ; tous cochés, le réglage s’efface : un nouveau modèle sera proposé aussi. */
  const saveShown = (provider: Provider, all: readonly string[], ids: string[]) => {
    if (!ids.length) return void notify({ title: a.keepOneModel });
    const next = { ...preferences.shownModels };
    if (all.every((id) => ids.includes(id))) delete next[provider];
    else next[provider] = ids;
    run(savePreference("shownModels", next));
  };

  const modelsOf = (provider: Provider) => {
    const models = catalog(provider).filter((model) => !model.older);
    const shown = shownModelsOf(models, preferences.shownModels[provider]).map((model) => model.id);
    const error = errorOf(provider);
    if (!models.length)
      return error ? (
        <Text size="meta" tone="muted">
          {error}
        </Text>
      ) : (
        <Skeleton shape="rect" height={26} />
      );
    if (models.length > MAX_TILES)
      return (
        <Button aria-label={a.chooseShownOf(PROVIDER_LABEL[provider])} onPress={() => setChoosing(provider)}>
          {a.shownCount(shown.length, models.length)}
        </Button>
      );
    return (
      <CheckTiles
        size="sm"
        hideLabel
        label={a.shownModels.title(PROVIDER_LABEL[provider])}
        options={models.map((model) => ({ id: model.id, label: modelOptionLabel(model) }))}
        value={shown}
        onChange={(ids) =>
          saveShown(
            provider,
            models.map((model) => model.id),
            ids,
          )
        }
      />
    );
  };

  /** « Peut lire les données secrètes » : tout le harnais, ou les seuls modèles déjà estampillés, nommés. */
  const secretOf = (provider: Provider) => {
    const stamped = (secrets?.models.harness ?? []).filter((entry) => entry.provider === provider);
    const isWhole = stamped.some((entry) => entry.model === ANY_MODEL);
    const names = stamped.map(({ model }) => catalog(provider).find((known) => known.id === model)?.name ?? model);
    const change = async (value: boolean) => {
      const models = value ? [ANY_MODEL] : stamped.map((entry) => entry.model);
      for (const model of models)
        useSecrets.getState().apply(await setSecretModel({ kind: "harness", provider, model, secret: value }));
    };
    return (
      <Toggle isSelected={stamped.length > 0} isDisabled={!secrets} onChange={(value) => run(change(value))}>
        {stamped.length && !isWhole ? a.readsSecretsWith(names.join(", ")) : a.readsSecrets}
      </Toggle>
    );
  };

  const programs = ALL_PROVIDERS.map((provider): ProgramCard => {
    const { site, login, hue, letter } = PROGRAMS[provider];
    const known = stateOf(probes[provider]);
    return {
      id: provider,
      label: PROVIDER_LABEL[provider],
      icon: <Text weight="strong">{letter}</Text>,
      hue,
      ...known,
      command: login,
      onOpenSite: () => void openExternal(site),
      onCheck: check,
      ...(known.state === "ready" ? { content: modelsOf(provider), footer: secretOf(provider) } : {}),
    };
  });

  const isChecking = ALL_PROVIDERS.some((provider) => probes[provider]?.status === "loading");
  const sections: SettingsSection[] = [
    {
      id: "harnesses",
      content: (
        <>
          <ProgramCards label={a.harnesses} programs={programs} />
          {choosing ? (
            <ShownModelsDialog
              provider={choosing}
              models={catalog(choosing).filter((model) => !model.older)}
              shownModels={preferences.shownModels}
              onSave={(next) => run(savePreference("shownModels", next))}
              onClose={() => setChoosing(undefined)}
            />
          ) : null}
        </>
      ),
    },
  ];

  // Sans harnais, la seule chose à faire est dans les cartes.
  if (installed?.length !== 0) {
    const { shownModels } = preferences;
    // Le harnais par défaut et son modèle ; chaque harnais garde le sien.
    const answers: ModelChoice = { provider: defaults.provider, ...(defaults.models[defaults.provider] ?? {}) };
    const saveAnswers = (next: ModelChoice | null) =>
      next
        ? save({
            ...defaults,
            provider: next.provider,
            models: { ...defaults.models, [next.provider]: { model: next.model, effort: next.effort } },
          })
        : undefined;
    const efforts = catalog(answers.provider).find((model) => model.id === answers.model)?.efforts ?? [];
    // Une échelle se dessine de trois à sept niveaux ; sinon, une pastille.
    const isScale = efforts.length >= 3 && efforts.length <= 7;
    const choiceRow = choiceRowOf(t, harness, shownModels);
    sections.push(
      {
        id: "answers",
        isLoading: installed === null,
        settings: [
          {
            id: "conversations",
            type: "selects",
            label: a.answers,
            selects: [
              modelPart({
                t,
                value: answers,
                providers: harness.providers,
                catalog,
                errorOf,
                shownModels,
                onChange: saveAnswers,
                ...(isScale && answers.effort
                  ? {
                      footerAction: {
                        label: a.effort.default,
                        onPress: () => run(Promise.resolve(saveAnswers({ ...answers, effort: undefined }))),
                      },
                    }
                  : {}),
              }),
              ...(isScale ? [] : [effortPart(t, answers, catalog, saveAnswers)]),
            ],
            ...(isScale
              ? {
                  scale: {
                    label: a.effort.label,
                    value: answers.effort ?? null,
                    levels: efforts.map((effort) => ({ value: effort, label: effortLabel(effort) })),
                    onChange: (effort) => saveAnswers({ ...answers, effort }),
                  },
                }
              : {}),
          },
        ],
      },
      {
        id: "others",
        layout: "row",
        isLoading: installed === null,
        settings: [
          choiceRow(
            "titling",
            a.titles,
            undefined,
            preferences.titling,
            (value) => savePreference("titling", value),
            a.sameAsConversations,
          ),
          choiceRow(
            "page-model",
            a.forModules,
            undefined,
            preferences.pageModel,
            (value) => savePreference("pageModel", value),
            a.sameAsConversations,
          ),
        ],
      },
    );
  }

  return {
    actions: [
      {
        id: "check",
        label: a.checkAgain,
        icon: <RefreshCw size={16} aria-hidden="true" />,
        isDisabled: isChecking,
        onPress: check,
      },
    ],
    sections: [...sections, { ...secret, advanced: true }],
  };
}
