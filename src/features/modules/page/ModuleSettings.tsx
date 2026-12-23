/**
 * Page d’un module, ouverte depuis Réglages › Modules : comment l’utilisateur s’en sert. Ce qui l’attend d’abord, ses
 * pages placées dans les Réglages, son agent, ses comptes, ce qu’il peut toucher, l’IA et les programmes qu’il utilise,
 * puis ses interrupteurs, ses données et sa version. Ce qui sert à le fabriquer est sur la page Création.
 *
 * Chemin de chargement :
 * - premier affichage : ce que l’espace, la fiche des modules et la dernière lecture savent déjà ;
 * - arrière-plan : la mise en route, l’agent, l’IA, les accès et la mémoire se lisent ensemble, sans réseau ; les
 *   programmes du module, qui lancent chacun `--version`, arrivent à leur tour ;
 * - panne : une lecture en échec le dit dans sa partie, et ne retient pas les autres.
 */
import {
  ArrowRight,
  Download,
  Eye,
  FileText,
  FolderPlus,
  GitBranch,
  KeyRound,
  RefreshCw,
  RotateCcw,
  SquareArrowOutUpRight,
  Trash2,
  Upload,
} from "lucide-react";
import { type ReactNode, useEffect } from "react";
import {
  type Access,
  AccessChips,
  type Action,
  Alert,
  Button,
  type Program,
  ProgramList,
  type Setting,
  type SettingsSection,
  Stack,
  Text,
  useConfirm,
} from "socle-ui";
import { useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { pickFile, pickFolder } from "../../../lib/native";
import type { ModuleSummary, ResolvedPage } from "../../../lib/types";
import { inExampleMode, setExampleMode } from "../../../shell/examples";
import { listIcon, NamedIcon } from "../../../shell/icons";
import { notify } from "../../../shell/notifications";
import { isCreator, useShell } from "../../../shell/store";
import type { RubricView } from "../../../shell/types";
import { useAccesses } from "../../access/accesses";
import { useModuleAgentSection } from "../../aiModels/moduleAgentSection";
import { useModuleFeaturesSection } from "../../aiModels/moduleFeatures";
import { useModuleMemory } from "../../memory/moduleMemory";
import { openSettings } from "../../settings/open";
import { openOnboarding } from "../../setup/Onboarding";
import { useModuleSetup } from "../../setup/useModuleSetup";
import { exportModuleData, useImportModuleData } from "../../space/moduleData";
import { hasExampleMode } from "../ExampleModePart";
import { countPendingUpdates, moduleActions, useModules } from "../store";
import { setModulePolicy, useShareSection } from "./ModuleCreation";
import { windowsSection } from "./ModulesRubric";
import { openSectionOf, useModuleMenu } from "./moduleMenu";
import { openModules } from "./open";

const NO_PAGES: ResolvedPage[] = [];

const failed = (title: string) => (error: unknown) =>
  notify({ title, description: errorMessage(error), tone: "error" });

/** Ce qui empêche le module de servir : une étape par compte, modèle ou skill qui manque ; la première d’abord. */
function useSetupSection(module: string): SettingsSection[] {
  const p = useT().rubrics.module;
  const setup = useModuleSetup().of(module);
  const missing = [
    ...(setup?.steps ?? [])
      .filter((step) => !step.optional && step.state !== "ready")
      .map((step) => ({ key: step.key, label: p.connect(step.label) })),
    ...(setup?.aiSteps ?? []).filter((step) => !step.optional && step.state !== "ready"),
    ...(setup?.skillSteps ?? [])
      .filter((step) => step.state !== "ready")
      .map((step) => ({ key: step.key, label: step.skill })),
  ];
  if (!missing.length) return [];
  return [
    {
      id: "setup",
      settings: missing.map(({ key, label }, index) => ({
        id: `step-${key}`,
        type: "step",
        label,
        state: index === 0 ? "current" : "todo",
        action: { id: "do", label: p.doStep, onPress: () => openOnboarding(module, "resume", key) },
      })),
    },
  ];
}

/** Les pages que le module place dans les Réglages : elles s’ouvrent en grand. */
function usePagesSection(module: string): SettingsSection[] {
  const t = useT();
  const pages = useShell((state) => state.snapshot?.settingsPages) ?? NO_PAGES;
  const own = pages.filter((page) => page.module === module && !page.hidden);
  if (!own.length) return [];
  return [
    {
      id: "pages",
      title: t.rubrics.modulePages,
      settings: own.map((page) => ({
        id: page.reference,
        type: "item",
        label: page.title,
        description: page.description || undefined,
        icon: page.icon ? <NamedIcon name={page.icon} size={16} /> : listIcon(FileText),
        actions: [
          {
            id: "open",
            label: t.rubrics.openPage,
            icon: listIcon(ArrowRight),
            primary: true,
            onPress: () => openSettings(page.reference),
          },
        ],
      })),
    },
  ];
}

/** Ses comptes : une puce chacun, avec ce qui ne va pas. Un compte facultatif jamais donné se branche d’ici. */
function useAccountsSection(module: string, name: string): SettingsSection[] {
  const p = useT().rubrics.module;
  const clients = useModules((state) => state.accounts?.clients.clients);
  const setup = useModuleSetup({ listen: false }).of(module);
  const accounts: Access[] = [
    ...(clients ?? [])
      .filter((client) => client.usedBy.some((use) => use.module === module))
      .map(
        (client): Access => ({
          id: client.id,
          label: client.label || client.id,
          icon: listIcon(KeyRound),
          status: client.status === "ready" ? { tone: "success" } : { tone: "danger", text: p.toFix },
          onPress: () => openModules({ tab: "accounts", entry: `client:${client.id}` }),
        }),
      ),
    ...(setup?.steps ?? [])
      .filter((step) => step.optional && !step.client)
      .map(
        (step): Access => ({
          id: step.key,
          label: p.connect(step.label),
          icon: listIcon(KeyRound),
          onPress: () => openOnboarding(module, "resume", step.key),
        }),
      ),
  ];
  if (!accounts.length) return [];
  return [{ id: "accounts", title: p.accounts, content: <AccessChips label={name} accesses={accounts} /> }];
}

/** Ce qu’il peut toucher : les accès accordés et les dossiers de l’ordinateur. Une croix retire, le bouton ajoute. */
function useAccessSection(module: string, name: string): SettingsSection {
  const t = useT();
  const m = t.modules.settings;
  const { owners, failures } = useAccesses();
  // Ses comptes ont leur propre partie, juste au-dessus.
  const own = owners?.find((owner) => owner.id === module)?.accesses.filter((access) => access.onRemove) ?? [];
  const add = async () => {
    const path = await pickFolder(m.foldersPick);
    if (path) await moduleActions.grantFolder(module, path).catch(failed(m.folderNotAdded));
  };
  return {
    id: "access",
    title: t.rubrics.module.touches,
    content: (
      <Stack gap={12}>
        <AccessChips label={name} accesses={own}>
          <Button icon={listIcon(FolderPlus)} onPress={() => void add()}>
            {m.addFolder}
          </Button>
        </AccessChips>
        {failures.map(({ title, detail }) => (
          <Alert key={title} tone="danger" title={title}>
            {detail}
          </Alert>
        ))}
      </Stack>
    ),
  };
}

/** Les programmes de l’ordinateur qu’il lance ; ce qui manque se répare sous sa ligne. Aucun programme : rien. */
function useProgramsSection(module: string): SettingsSection[] {
  const t = useT();
  const m = t.modules.settings;
  const tools = useModules((state) => state.cli[module]);
  const failure = useModules((state) => state.failures.cli);
  useEffect(() => {
    void useModules.getState().loadCli(module);
  }, [module]);
  const reload = () => useModules.getState().loadCli(module);
  const choose = (tool: string, path: string | null) =>
    moduleActions.chooseCli(module, tool, path).then(reload).catch(failed(m.cliNotChosen));
  if (tools ? !tools.length : !failure) return [];
  const programs = (tools ?? []).map(
    (tool): Program => ({
      id: tool.name,
      label: tool.command,
      state: tool.state === "missing" ? "missing" : tool.state === "outdated" ? "outdated" : "ready",
      ...(tool.version ? { version: tool.version } : {}),
      ...(tool.expected ? { needed: tool.expected } : {}),
      ...(tool.install ? { command: tool.install } : {}),
      onCheck: reload,
      onChoose: () =>
        void pickFile(m.cliPick(tool.command)).then((path) => (path ? choose(tool.name, path) : undefined)),
      ...(tool.chosen ? { onReset: () => void choose(tool.name, null) } : {}),
    }),
  );
  return [
    {
      id: "programs",
      title: t.rubrics.module.programs,
      content: tools ? (
        <ProgramList label={t.rubrics.module.programs} programs={programs} />
      ) : (
        <Alert tone="danger">{failure}</Alert>
      ),
    },
  ];
}

/** Ses interrupteurs : la mémoire, les mises à jour, les données d’exemple. */
function useSwitchesSection(summary: ModuleSummary | undefined, module: string): SettingsSection {
  const t = useT();
  const p = t.rubrics.module;
  const memory = useModuleMemory(summary);
  const snapshot = useShell((state) => state.snapshot);
  const update = useModules((state) => state.updates.find((candidate) => candidate.module === module));
  const isImported = useModules(
    (state) => state.overview?.find((candidate) => candidate.module === module)?.origin.kind === "marketplace",
  );
  const inherited = update?.inheritedPolicy ?? "manual";
  const settings: Setting[] = [
    ...memory.settings,
    ...(isImported
      ? [
          {
            id: "auto",
            type: "switch" as const,
            label: p.updatesAlone,
            icon: listIcon(RefreshCw),
            value: update?.policy === "auto",
            onChange: (on: boolean) => {
              const next = on ? "auto" : "manual";
              void setModulePolicy(module, next === inherited ? null : next);
            },
          },
        ]
      : []),
    ...(summary && snapshot && hasExampleMode(summary, snapshot)
      ? [
          {
            id: "examples",
            type: "switch" as const,
            label: p.examples,
            icon: listIcon(Eye),
            value: inExampleMode(snapshot, module),
            onChange: (on: boolean) => setExampleMode(module, on),
          },
        ]
      : []),
  ];
  return {
    id: "switches",
    settings,
    ...(memory.error ? { content: <Alert tone="danger">{memory.error}</Alert> } : {}),
  };
}

export function useModulePage(module: string): RubricView {
  const t = useT();
  const p = t.rubrics.module;
  const m = t.modules.installed;
  const confirm = useConfirm();
  const importData = useImportModuleData();
  const creator = useShell(isCreator);
  const snapshot = useShell((state) => state.snapshot);
  const summary = snapshot?.modules.find((candidate) => candidate.id === module);
  const overview = useModules((state) => state.overview?.find((candidate) => candidate.module === module));
  const update = useModules((state) => state.updates.find((candidate) => candidate.module === module));
  const menu = useModuleMenu();
  const name = summary?.name || module;

  const setup = useSetupSection(module);
  const pages = usePagesSection(module);
  const agent = useModuleAgentSection(module);
  const accounts = useAccountsSection(module, name);
  const access = useAccessSection(module, name);
  const features = useModuleFeaturesSection(module);
  const programs = useProgramsSection(module);
  const switches = useSwitchesSection(summary, module);
  const share = useShareSection(module);
  // Les travaux d’IA ne s’affichent que si le module en a, ou si leur lecture a échoué.
  const hasFeatures = (features.settings?.length ?? 0) > 0 || Boolean(features.content);

  const others = overview ? menu.menu(overview) : [];
  const other = (id: string) => others.find((action) => action.id === id);
  const isImported = overview?.origin.kind === "marketplace";
  const isKept = update?.policy === "blocked";

  const open = openSectionOf(snapshot, module);
  const inMenu = new Set(["publish", "edit", "share", "merge", "split"]);
  const actions: Action[] = [
    ...(open
      ? [{ id: "open", label: t.rubrics.openPage, icon: listIcon(SquareArrowOutUpRight), primary: true, onPress: open }]
      : []),
    { id: "configure", label: p.setUpAgain, onPress: () => openOnboarding(module, "first") },
    ...(isImported
      ? [
          {
            id: "keep",
            label: isKept ? p.follow : p.keep,
            onPress: () => void setModulePolicy(module, isKept ? null : "blocked"),
          },
        ]
      : []),
    ...others.filter((action) => inMenu.has(action.id)).map((action) => ({ ...action, primary: false })),
  ];

  /** Un bouton pour une action du menu, avec sa question s’il faut la poser. */
  const button = (action: Action | undefined, label: string, icon: ReactNode) => {
    if (!action) return null;
    const press = async () => {
      const ask = action.confirm;
      if (ask && typeof ask === "object") {
        const { title, message, confirmLabel = label } = ask;
        if (!(await confirm({ title, message, confirmLabel }))) return;
      }
      await action.onPress?.();
    };
    return (
      <Button icon={icon} onPress={() => void press()}>
        {label}
      </Button>
    );
  };
  const next = update && countPendingUpdates([update]) ? update : undefined;
  const version = overview?.version ?? summary?.version ?? "";
  const notes = [
    ...(overview?.update?.blocked ? [m.blocked(overview.update.available ?? "", overview.update.blocked)] : []),
    ...(overview?.update?.sourceMissing ? [p.sourceMissing] : []),
  ];

  return {
    actions,
    sections: [
      ...setup,
      ...pages,
      agent,
      ...accounts,
      access,
      ...(hasFeatures ? [features] : []),
      ...programs,
      ...(switches.settings?.length || switches.content ? [switches] : []),
      ...share,
      {
        id: "version",
        content: (
          <Stack gap={16}>
            {notes.map((note) => (
              <Alert key={note} tone="warning">
                {note}
              </Alert>
            ))}
            <Stack direction="row" gap={8} wrap>
              {next ? (
                <Button variant="primary" icon={listIcon(RefreshCw)} onPress={() => void menu.update(next)}>
                  {p.passTo(next.available ?? "")}
                </Button>
              ) : null}
              <Button icon={listIcon(Upload)} onPress={() => void exportModuleData(module, name)}>
                {p.export}
              </Button>
              <Button icon={listIcon(Download)} onPress={() => void importData(module, name)}>
                {p.import}
              </Button>
              {button(other("rollback"), p.back, listIcon(RotateCcw))}
              {creator || overview?.update?.sourceMissing ? button(other("detach"), p.mine, listIcon(GitBranch)) : null}
              {summary ? (
                <Button icon={listIcon(Trash2)} onPress={() => menu.uninstall(summary)}>
                  {p.remove}
                </Button>
              ) : null}
            </Stack>
            {version ? (
              <Text size="meta" tone="muted">
                {p.version(version, overview?.origin.name ?? "")}
              </Text>
            ) : null}
          </Stack>
        ),
      },
      ...windowsSection(menu.dialogs),
    ],
  };
}
