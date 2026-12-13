/**
 * Rubrique « Agent » des Réglages, décrite par données pour `SettingsPage` de Socle (refonte des Réglages, 2.4) :
 * une ligne par harnais, trois choix par défaut en pastilles (`selects`, D-452), l’autonomie en choix visibles
 * (`choice`, D-451), l’éditeur de texte, les skills et les conversations archivées.
 */
import { ListChecks, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import {
  Button,
  Checkbox,
  EmptyState,
  Modal,
  SearchInput,
  type Setting,
  type SettingMenuSection,
  type SettingSelectPart,
  type SettingsSection,
  type SettingTag,
} from "socle-ui";
import { Stack } from "../../kit";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { effortLabel } from "../agent/effort";
import {
  ALL_PROVIDERS,
  type Autonomy,
  checkHarnesses,
  type HarnessModel,
  listModels,
  PROVIDER_LABEL,
  type Provider,
  type probe,
  useHarnesses,
  useInstalledProviders,
} from "../agent/harness";
import {
  type ModelChoice,
  type ShownModels,
  shownModelsOf,
  useAgentPreferences,
  usePreferences,
} from "../agent/panel/agentPreferences";
import { type AgentDefaults, useAgents } from "../agent/store";
import { useSkillsSections } from "../skills/SkillsSettings";
import { useArchivedSection } from "./ArchivedConversations";

type ProbeResult = Awaited<ReturnType<typeof probe>>;
type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "error"; message: string };

export const AUTONOMY: Array<{ value: Autonomy; label: string; description: string }> = [
  {
    value: "ask",
    label: "Libre dans ses dossiers, accord ailleurs",
    description:
      "L’agent lit et écrit sans demander dans le dossier de l’espace de travail et dans le dossier de travail. Il vous présente une carte d’accord pour lancer une commande, écrire ailleurs ou accéder au réseau.",
  },
  {
    value: "auto",
    label: "Autonomie totale",
    description: "L’agent ne demande jamais : commandes, écritures et réseau partout où son CLI le permet.",
  },
  {
    value: "strict",
    label: "Accord à chaque action",
    description:
      "L’agent demande votre accord avant chaque écriture et chaque commande, même dans l’espace de travail.",
  },
];

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const TEXT_EDITOR_DIRECTORY_PLACEHOLDER = "{{directory}}";

/** Erreur de la commande de l’éditeur, repris de `validateTextEditorCommand` de OneApp. */
export function validateTextEditorCommand(command: string): string | undefined {
  const value = command.trim();
  if (!value) return "Saisissez la commande de lancement de l’éditeur.";
  if (!value.includes(TEXT_EDITOR_DIRECTORY_PLACEHOLDER))
    return `Ajoutez ${TEXT_EDITOR_DIRECTORY_PLACEHOLDER} pour transmettre le dossier à l’éditeur.`;
  let quoted = false;
  for (const character of value) if (character === '"') quoted = !quoted;
  if (quoted) return "Fermez les guillemets de la commande de l’éditeur.";
  return undefined;
}

/** Le numéro seul : « codex-cli 0.169.0 » ou « 2.1.3 (Claude Code) » donnent « 0.169.0 » et « 2.1.3 ». */
export function versionNumber(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  return raw.match(/\d+(?:\.\d+)+(?:[-+][\w.]+)?/)?.[0] ?? raw.trim();
}

/**
 * État d’un harnais en un seul `Badge`, le plus important (refonte, 2.5, règle 5), dans la colonne d’état de la section
 * (D-456) ; sa version, en `code` (D-454) ; et sa phrase : ce qu’il faut faire, s’il y a lieu.
 */
function harnessState(provider: Provider, state: Loadable<ProbeResult> | undefined) {
  const label = PROVIDER_LABEL[provider];
  if (!state || state.status === "loading")
    return { tag: { label: "Vérification…", tone: "pending" } as SettingTag, description: undefined, code: undefined };
  if (state.status === "error")
    return {
      tag: { label: "État inconnu", tone: "neutral" } as SettingTag,
      description: `L’état de ${label} n’a pas pu être vérifié : ${state.message}`,
      code: undefined,
    };
  if (!state.value.installed)
    return {
      tag: { label: "Non installé", tone: "neutral" } as SettingTag,
      description: `Pas trouvé sur cet ordinateur. Installez ${label}, puis connectez-vous dans un terminal ; Alfred le détecte à la prochaine vérification.`,
      code: undefined,
    };
  const code = versionNumber(state.value.version);
  if (state.value.loggedIn === false)
    return {
      tag: { label: "Non connecté", tone: "warning" } as SettingTag,
      description: `Connectez-vous à ${label} dans un terminal pour qu’Alfred puisse l’utiliser.`,
      code,
    };
  return {
    tag: { label: state.value.loggedIn === true ? "Connecté" : "Installé", tone: "success" } as SettingTag,
    description: undefined,
    code,
  };
}

/** Clé d’un modèle dans un menu : le harnais, puis le modèle (vide : son modèle par défaut). */
const keyOf = (provider: Provider, model?: string) => `${provider}|${model ?? ""}`;

function parseKey(key: string): { provider: Provider; model?: string } {
  const [provider, model] = key.split("|") as [Provider, string];
  return { provider, model: model || undefined };
}

/** « Comme les conversations » dans le menu du nommage et des pages. */
const SAME = "__comme";
/** « Effort par défaut » dans le menu de l’effort. */
const DEFAULT_EFFORT = "__defaut";

/** Un choix de modèle avec l’effort gardé s’il existe pour le nouveau modèle (D-450). */
function withEffort(next: { provider: Provider; model?: string }, effort: string | undefined, models: HarnessModel[]) {
  const levels = next.model ? (models.find((model) => model.id === next.model)?.efforts ?? []) : [];
  return {
    provider: next.provider,
    ...(next.model ? { model: next.model } : {}),
    ...(effort && levels.includes(effort) ? { effort } : {}),
  } satisfies ModelChoice;
}

/**
 * Partie « modèle » d’une ligne `selects` (D-452) : une section par harnais, « Modèle par défaut » puis ses modèles
 * affichés ; le harnais se déduit du modèle. Une liste en erreur le dit dans sa section. `inherit` ajoute en tête
 * « Comme les conversations ».
 */
function modelPart({
  value,
  providers,
  catalog,
  errorOf,
  shownModels,
  inherit,
  onChange,
  onChooseShown,
  allow,
}: {
  value: ModelChoice | null;
  providers: readonly Provider[];
  catalog: (provider: Provider) => HarnessModel[];
  errorOf: (provider: Provider) => string | undefined;
  shownModels: ShownModels;
  inherit?: string;
  onChange: (next: ModelChoice | null) => unknown;
  onChooseShown?: () => void;
  /** Module secret : un modèle qui n’est pas secret reste visible, inactif, avec sa raison. */
  allow?: (choice: ModelChoice) => boolean;
}): SettingSelectPart {
  const refused = (provider: Provider, model?: string) =>
    allow && !allow({ provider, ...(model ? { model } : {}) })
      ? { isDisabled: true, disabledReason: "Pas un modèle secret : estampillez-le dans Réglages → Modèles d’IA." }
      : {};
  // Un harnais choisi puis désinstallé reste affiché : le réglage n’est pas perdu en silence.
  const listed = value && !providers.includes(value.provider) ? [...providers, value.provider] : providers;
  const sections: SettingMenuSection[] = listed.map((provider) => {
    const selected = value?.provider === provider ? value.model : undefined;
    const shown = shownModelsOf(catalog(provider), shownModels[provider], selected);
    const error = errorOf(provider);
    return {
      title: providers.includes(provider) ? PROVIDER_LABEL[provider] : `${PROVIDER_LABEL[provider]} (non installé)`,
      options: [
        { id: keyOf(provider), label: "Modèle par défaut", ...refused(provider) },
        // Un modèle choisi absent de la liste (renommé, liste en erreur) reste coché.
        ...(selected && !shown.some((model) => model.id === selected)
          ? [{ id: keyOf(provider, selected), label: selected, ...refused(provider, selected) }]
          : []),
        ...shown.map((model) => ({ id: keyOf(provider, model.id), label: model.name, ...refused(provider, model.id) })),
        ...(error ? [{ id: `${provider}#erreur`, label: "Liste des modèles", disabledReason: error }] : []),
      ],
    };
  });
  return {
    id: "model",
    label: "Modèle",
    value: value ? keyOf(value.provider, value.model) : SAME,
    options: inherit ? [{ options: [{ id: SAME, label: inherit }] }, ...sections] : sections,
    ...(onChooseShown ? { footerAction: { label: "Choisir les modèles affichés…", onPress: onChooseShown } } : {}),
    onChange: (key) => {
      if (key === SAME) return onChange(null);
      const next = parseKey(key);
      return onChange(withEffort(next, value?.effort, catalog(next.provider)));
    },
  };
}

/** Partie « effort » : « Effort par défaut », puis les seuls niveaux du modèle ; sans niveau, la pastille disparaît. */
function effortPart(
  value: ModelChoice | null,
  catalog: (provider: Provider) => HarnessModel[],
  onChange: (next: ModelChoice) => unknown,
): SettingSelectPart {
  const efforts = value?.model
    ? (catalog(value.provider).find((model) => model.id === value.model)?.efforts ?? [])
    : [];
  return {
    id: "effort",
    label: "Effort",
    value: value?.effort ?? DEFAULT_EFFORT,
    options:
      value && efforts.length
        ? [
            { id: DEFAULT_EFFORT, label: "Effort par défaut" },
            ...efforts.map((effort) => ({ id: effort, label: effortLabel(effort) })),
          ]
        : [],
    onChange: (effort) => {
      if (!value) return;
      const { effort: _previous, ...rest } = value;
      return onChange(effort === DEFAULT_EFFORT ? rest : { ...rest, effort });
    },
  };
}

/** Choix des modèles affichés d’un harnais : une recherche et une case par modèle. */
function ShownModelsDialog({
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
  const shown = shownModels[provider];
  const isShown = (id: string) => !shown || shown.includes(id);
  const search = query.trim().toLocaleLowerCase("fr");
  const visible = models.filter((model) => `${model.name} ${model.id}`.toLocaleLowerCase("fr").includes(search));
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
      title={`Modèles ${PROVIDER_LABEL[provider]}`}
      description={`${shownCount} affiché${shownCount > 1 ? "s" : ""} sur ${models.length}. Un modèle masqué reste utilisable s’il est déjà choisi.`}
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
        <SearchInput
          label={`les modèles ${PROVIDER_LABEL[provider]}`}
          onChange={(criteria) => setQuery(criteria.text)}
        />
        {visible.length ? (
          <Stack gap="sm">
            {visible.map((model) => (
              <Checkbox
                key={model.id}
                isSelected={isShown(model.id)}
                description={
                  model.efforts.length ? model.efforts.map(effortLabel).join(" · ") : "raisonnement par défaut"
                }
                onChange={() => toggle(model.id)}
              >
                {model.name}
              </Checkbox>
            ))}
          </Stack>
        ) : (
          <EmptyState size="compact" title="Aucun modèle trouvé" description="Modifiez votre recherche." />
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
  return (
    <>
      <Button isDisabled={!shown} onPress={onAll}>
        Tout afficher
      </Button>
      <Button isDisabled={none} onPress={onNone}>
        Tout masquer
      </Button>
    </>
  );
}

/** Rubrique « Agent » des Réglages : harnais, choix par défaut, autonomie, éditeur, conversations archivées. */
/**
 * Modèles des harnais installés, lus pour un écran : une liste par harnais, relue à la demande. Les harnais sont
 * vérifiés au démarrage d’Alfred ; tant que la première vérification n’est pas finie, tous sont proposés.
 */
export function useHarnessCatalog() {
  const cwd = useShell((state) => state.snapshot?.path ?? state.info?.home ?? "");
  const installed = useInstalledProviders();
  const [models, setModels] = useState<Partial<Record<Provider, Loadable<HarnessModel[]>>>>({});
  const loadModels = useCallback(
    (provider: Provider) => {
      // Une relecture garde la liste affichée jusqu’à la nouvelle.
      setModels((current) =>
        current[provider]?.status === "ready" ? current : { ...current, [provider]: { status: "loading" } },
      );
      listModels(provider, cwd).then(
        (value) => setModels((current) => ({ ...current, [provider]: { status: "ready", value } })),
        (error) =>
          setModels((current) => ({ ...current, [provider]: { status: "error", message: errorMessage(error) } })),
      );
    },
    [cwd],
  );
  const installedKey = (installed ?? []).join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: `installedKey` résume la liste des harnais installés.
  useEffect(() => {
    for (const provider of installed ?? []) loadModels(provider);
  }, [loadModels, installedKey]);
  const catalog = (provider: Provider) => {
    const loaded = models[provider];
    return loaded?.status === "ready" ? loaded.value : [];
  };
  const errorOf = (provider: Provider) => {
    const loaded = models[provider];
    return loaded?.status === "error"
      ? `Liste des modèles indisponible : ${loaded.message} Vérifiez que le CLI est installé et connecté.`
      : undefined;
  };
  return { installed, providers: installed ?? ALL_PROVIDERS, loadModels, catalog, errorOf };
}

/** Ligne `selects` d’un choix de modèle : harnais et modèle, puis effort. */
export type ChoiceRow = (
  id: string,
  label: string,
  description: string,
  value: ModelChoice | null,
  onChange: (next: ModelChoice | null) => unknown,
  inherit?: string,
  allow?: (choice: ModelChoice) => boolean,
) => Setting;

function choiceRowOf(
  harness: ReturnType<typeof useHarnessCatalog>,
  shownModels: ShownModels,
  onChooseShown?: (value: ModelChoice | null) => () => void,
): ChoiceRow {
  return (id, label, description, value, onChange, inherit, allow) => ({
    id,
    type: "selects",
    label,
    description,
    selects: [
      modelPart({
        value,
        providers: harness.providers,
        catalog: harness.catalog,
        errorOf: harness.errorOf,
        shownModels,
        inherit,
        onChange,
        onChooseShown: onChooseShown?.(value),
        allow,
      }),
      effortPart(value, harness.catalog, onChange),
    ],
  });
}

/** Le choix de modèle des réglages des agents, pour un autre écran (les réglages d’un module). */
export function useAgentChoiceRow(): ChoiceRow {
  const harness = useHarnessCatalog();
  const preferences = usePreferences();
  return choiceRowOf(harness, preferences.shownModels);
}

export function useAgentSections(): SettingsSection[] {
  const defaults = useAgents((state) => state.defaults);
  const ready = useAgents((state) => state.ready);
  const probes = useHarnesses((state) => state.probes);
  const harness = useHarnessCatalog();
  const { installed, loadModels, catalog } = harness;
  const preferences = usePreferences();
  const savePreference = useAgentPreferences((state) => state.save);
  const preferencesStatus = useAgentPreferences((state) => state.status);
  const [choosing, setChoosing] = useState<Provider>();
  // L’éditeur s’active d’abord ici ; il s’enregistre avec sa commande.
  const [editorWanted, setEditorWanted] = useState(false);
  const archived = useArchivedSection();
  const skills = useSkillsSections();

  useEffect(() => {
    if (!ready)
      void useAgents
        .getState()
        .load()
        .catch(() => {});
  }, [ready]);

  /** Réglage immédiat : un échec remet la valeur précédente et le signale. */
  const save = async (next: AgentDefaults) => {
    const previous = useAgents.getState().defaults;
    try {
      await useAgents.getState().setDefaults(next);
    } catch (error) {
      useAgents.setState({ defaults: previous });
      throw error;
    }
  };

  const checking = ALL_PROVIDERS.some((provider) => probes[provider]?.status === "loading");
  const none = installed !== null && installed.length === 0;

  const harnessRows: Setting[] = ALL_PROVIDERS.map((provider) => {
    const list = catalog(provider);
    const shown = preferences.shownModels[provider];
    const shownCount = shown ? list.filter(({ id }) => shown.includes(id)).length : list.length;
    const { tag, description, code } = harnessState(provider, probes[provider]);
    const usable = installed === null || installed.includes(provider);
    return {
      id: `harness-${provider}`,
      type: "item",
      label: PROVIDER_LABEL[provider],
      code,
      description:
        [description, usable && list.length ? `${shownCount} modèles affichés sur ${list.length}` : undefined]
          .filter(Boolean)
          .join(" · ") || undefined,
      tags: [tag],
      actions: [
        {
          id: "models",
          label: `Choisir les modèles affichés de ${PROVIDER_LABEL[provider]}`,
          icon: <ListChecks size={16} aria-hidden="true" />,
          isHidden: !usable,
          isDisabled: !list.length,
          onPress: () => setChoosing(provider),
        },
      ],
    };
  });

  // Les choix des conversations : le harnais par défaut et son modèle ; chaque harnais garde le sien.
  const conversations: ModelChoice = { provider: defaults.provider, ...(defaults.models[defaults.provider] ?? {}) };
  const saveConversations = (next: ModelChoice | null) => {
    if (!next) return;
    return save({
      ...defaults,
      provider: next.provider,
      models: { ...defaults.models, [next.provider]: { model: next.model, effort: next.effort } },
    });
  };
  const chooseShown = (value: ModelChoice | null) => () => setChoosing(value?.provider ?? defaults.provider);
  const choiceRow = choiceRowOf(harness, preferences.shownModels, chooseShown);
  const preference = (key: "titling" | "pageModel") => (value: ModelChoice | null) => savePreference(key, value);
  const textEditor = preferences.textEditor?.command ?? "";
  const editorOn = Boolean(textEditor) || editorWanted;

  const sections: SettingsSection[] = [
    {
      id: "harnesses",
      title: "Harnais",
      statusColumn: true,
      description: "Les agents installés sur cet ordinateur. Installation et connexion se font dans un terminal.",
      actions: [
        {
          id: "check",
          label: "Vérifier de nouveau les harnais",
          icon: <RefreshCw size={16} aria-hidden="true" />,
          isDisabled: checking,
          onPress: () => {
            // Comme « Actualiser les modèles » de OneApp : vérifier le harnais relit aussi ses modèles.
            void checkHarnesses();
            for (const provider of installed ?? []) loadModels(provider);
          },
        },
      ],
      settings: none ? [] : harnessRows,
      content: none ? (
        <EmptyState
          size="compact"
          title="Aucun agent installé"
          description="Installez Claude Code, Codex ou OpenCode sur ce poste, puis connectez-vous-y dans un terminal. Vérifiez ensuite de nouveau : l’agent apparaîtra ici et dans le menu."
        />
      ) : choosing ? (
        <ShownModelsDialog
          provider={choosing}
          models={catalog(choosing)}
          shownModels={preferences.shownModels}
          onSave={(next) =>
            void savePreference("shownModels", next).catch((error) =>
              notify({
                title: "Le réglage des agents n’a pas été enregistré",
                description: errorMessage(error),
                tone: "error",
              }),
            )
          }
          onClose={() => setChoosing(undefined)}
        />
      ) : undefined,
    },
  ];

  if (!none) {
    sections.push({
      id: "defaults",
      title: "Par défaut",
      description: "Le modèle et l’effort de départ. Chaque conversation peut les changer.",
      isLoading: installed === null,
      settings: [
        choiceRow(
          "conversations",
          "Conversations",
          "L’agent qui répond quand vous ouvrez une conversation.",
          conversations,
          saveConversations,
        ),
        choiceRow(
          "titling",
          "Nommage",
          "Le modèle qui donne un nom aux conversations d’après leur premier message.",
          preferences.titling,
          preference("titling"),
          "Comme les conversations",
        ),
        choiceRow(
          "page-model",
          "Pages et fonctions",
          "Pour résumer, classer ou rédiger depuis vos pages et vos fonctions.",
          preferences.pageModel,
          preference("pageModel"),
          "Comme les conversations",
        ),
      ],
    });
  }

  sections.push(
    {
      id: "autonomy",
      title: "Autonomie",
      settings: [
        {
          id: "autonomy",
          type: "choice",
          label: "Autonomie par défaut",
          description: "Ce que l’agent peut faire sans vous demander. Chaque conversation peut la changer.",
          value: defaults.autonomy,
          options: AUTONOMY.map((level) => ({ id: level.value, label: level.label, description: level.description })),
          onChange: (value) => save({ ...defaults, autonomy: value as Autonomy }),
        },
      ],
    },
    {
      id: "text-editor",
      title: "Éditeur de texte",
      description: "Ouvre le dossier de travail d’une conversation depuis la barre de la page Agent.",
      settings: [
        {
          id: "enabled",
          type: "switch",
          label: "Activer l’éditeur de texte",
          value: editorOn,
          isDisabled: preferencesStatus === "loading",
          onChange: async (on) => {
            setEditorWanted(on);
            if (!on && textEditor) await savePreference("textEditor", null);
          },
        },
        ...(editorOn
          ? [
              {
                id: "command",
                type: "text",
                label: "Commande de lancement",
                description: `Insérez ${TEXT_EDITOR_DIRECTORY_PLACEHOLDER} à l’endroit où le dossier doit être transmis. Les guillemets sont nécessaires si le chemin contient des espaces.`,
                value: textEditor,
                width: "lg",
                isDisabled: preferencesStatus === "loading",
                placeholder: `code --reuse-window "${TEXT_EDITOR_DIRECTORY_PLACEHOLDER}"`,
                validate: (value: string) => (value.trim() ? validateTextEditorCommand(value) : null),
                onChange: (value: string) =>
                  savePreference("textEditor", value.trim() ? { command: value.trim() } : null),
              } satisfies Setting,
            ]
          : []),
      ],
    },
    ...skills,
    archived,
  );
  return sections;
}
