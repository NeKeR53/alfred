/**
 * Palette de commandes : son raccourci (Cmd+K ou Ctrl+K par défaut) l’ouvre et la ferme. Elle mène à chaque page et onglet, lance les
 * fonctions de l’espace, ouvre les conversations avec l’agent et bascule le thème. La liste se recalcule à chaque
 * ouverture : une page créée par l’agent y apparaît d’elle-même. C’est `CommandPalette` de socle-ui (D-522) : on tape
 * (sans casse ni accents), les flèches parcourent, Entrée lance, et les derniers choix reviennent en tête. Une fonction
 * qui exige une entrée ouvre son propre écran, une modale, après la palette.
 */
import {
  Activity,
  Bot,
  Gauge,
  Languages,
  MessageSquare,
  MessageSquarePlus,
  Moon,
  Palette,
  Play,
  ScrollText,
  Settings,
  Sun,
} from "lucide-react";
import { type FormEvent, useId, useState } from "react";
import {
  Button,
  type CommandGroup,
  type CommandItem,
  Modal,
  SOCLE_LOCALES,
  SOCLE_THEMES,
  CommandPalette as SoclePalette,
  socleMessages,
  TextArea,
  themeDisplayName,
  useSocle,
} from "socle-ui";
import { create } from "zustand";
import { messages, useT } from "../../i18n";
import { Row, Stack } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { ResolvedFunction } from "../../lib/types";
import { useAppearanceStore } from "../../shell/appearance";
import { NamedIcon, SectionIcon } from "../../shell/icons";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { isCreator, useShell } from "../../shell/store";
import { openActivity } from "../activity/open";
import { conversationLabel, delegateRole } from "../agent/conversationTree";
import { listedConversations } from "../agent/pageOrigin";
import { useAgents } from "../agent/store";
import { ALFRED_AGENT, knownAgents, rosterStore, workingAgents } from "../roster/store";
import { buildSettingsTabs, openSettings } from "../settings/tabs";

interface PaletteState {
  open: boolean;
  setOpen: (open: boolean) => void;
  toggle: () => void;
  /** Moniteur de performance ouvert (chargé à la demande, monté seulement ouvert). */
  monitor: boolean;
  setMonitor: (monitor: boolean) => void;
  /** Fonction choisie dans la palette, dont la modale demande l’entrée. */
  inputFor?: ResolvedFunction;
  setInputFor: (fn: ResolvedFunction | undefined) => void;
}

export const usePalette = create<PaletteState>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
  toggle: () => set((state) => ({ open: !state.open })),
  monitor: false,
  setMonitor: (monitor) => set({ monitor }),
  inputFor: undefined,
  setInputFor: (inputFor) => set({ inputFor }),
}));

type Schema = { type?: string; required?: unknown; properties?: Record<string, Schema>; default?: unknown } | null;

const requiredInputs = (schema: unknown): string[] => {
  const required = (schema as Schema)?.required;
  return Array.isArray(required) ? required.filter((key): key is string => typeof key === "string") : [];
};

function sample(schema: Schema | undefined): unknown {
  if (schema?.default !== undefined) return schema.default;
  switch (schema?.type) {
    case "string":
      return "";
    case "number":
    case "integer":
      return 0;
    case "boolean":
      return false;
    case "array":
      return [];
    case "object":
      return {};
    default:
      return null;
  }
}

/** Entrée à compléter : les champs requis, avec une valeur vide de leur type. */
function template(schema: unknown): string {
  const properties = (schema as Schema)?.properties ?? {};
  const input = Object.fromEntries(requiredInputs(schema).map((key) => [key, sample(properties[key])]));
  return JSON.stringify(input, null, 2);
}

function summarize(result: unknown): string {
  if (result === undefined || result === null) return messages().palette.noResult;
  const text = typeof result === "string" ? result : JSON.stringify(result, null, 1);
  return text.length > 400 ? `${text.slice(0, 399)}…` : text;
}

async function runFunction(fn: ResolvedFunction, input: unknown) {
  const t = messages().palette;
  try {
    const result = await invoke("functions.call", { function: fn.reference, input });
    notify({
      tone: "success",
      title: t.functionDone(fn.reference),
      description: summarize(result),
      source: t.source,
    });
  } catch (error) {
    notify({
      tone: "error",
      title: t.functionFailed(fn.reference),
      description: errorMessage(error),
      source: t.source,
    });
  }
}

/** Entrée JSON d’une fonction qui a des champs requis, puis « Lancer ». */
function FunctionInput({
  fn,
  onBack,
  onRun,
}: {
  fn: ResolvedFunction;
  onBack: () => void;
  onRun: (input: unknown) => void;
}) {
  const t = useT();
  const formId = useId();
  const [text, setText] = useState(() => template(fn.input));
  const [error, setError] = useState<string>();
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    try {
      onRun(JSON.parse(text));
    } catch {
      setError(t.palette.invalidJson);
    }
  };
  return (
    <form id={formId} noValidate onSubmit={submit}>
      <Stack gap="md">
        {/* biome-ignore lint/a11y/noStaticElementInteractions: Mod+Entrée lance la fonction depuis le champ. */}
        <div
          onKeyDown={(event) => {
            if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
              event.preventDefault();
              submit();
            }
          }}
        >
          <TextArea
            label={t.palette.inputOf(fn.reference)}
            isRequired
            description={t.palette.inputHelp(fn.description ?? "", requiredInputs(fn.input).join(", "))}
            value={text}
            minRows={8}
            error={error}
            onChange={(value) => {
              setText(value);
              setError(undefined);
            }}
          />
        </div>
        <Row justify="end">
          <Button onPress={onBack}>{t.palette.back}</Button>
          <Button variant="primary" type="submit" form={formId}>
            {t.palette.run}
          </Button>
        </Row>
      </Stack>
    </form>
  );
}

/**
 * Le raccourci reste monté ; la palette et la modale d’entrée ne le sont qu’ouvertes. Fermée, la palette ne suit ni
 * l’espace, ni le thème, ni les conversations : elle ne se rend pas à chacun de leurs changements.
 */
export function CommandPalette() {
  const open = usePalette((state) => state.open);
  const inputFor = usePalette((state) => state.inputFor);
  useShortcut("palette", () => usePalette.getState().toggle());
  return (
    <>
      {open ? <OpenPalette /> : null}
      {inputFor ? <FunctionInputModal fn={inputFor} /> : null}
    </>
  );
}

function FunctionInputModal({ fn }: { fn: ResolvedFunction }) {
  const t = useT();
  const setInputFor = usePalette((state) => state.setInputFor);
  const setOpen = usePalette((state) => state.setOpen);
  return (
    <Modal
      isOpen
      onOpenChange={(next) => {
        if (!next) setInputFor(undefined);
      }}
      title={t.palette.runTitle(fn.reference)}
    >
      <FunctionInput
        fn={fn}
        onBack={() => {
          setInputFor(undefined);
          setOpen(true);
        }}
        onRun={(input) => {
          setInputFor(undefined);
          void runFunction(fn, input);
        }}
      />
    </Modal>
  );
}

function OpenPalette() {
  const t = useT();
  const appearance = useAppearanceStore.getState;
  const locale = useAppearanceStore((state) => state.locale);
  const themeName = useAppearanceStore((state) => state.themeName);
  const userThemes = useAppearanceStore((state) => state.userThemes);
  const setOpen = usePalette((state) => state.setOpen);
  const setInputFor = usePalette((state) => state.setInputFor);
  const snapshot = useShell((state) => state.snapshot);
  const theme = useShell((state) => state.theme);
  const headers = useAgents((state) => state.headers);
  const socle = useSocle();
  const creator = useShell(isCreator);
  // Liste tenue par le menu de gauche (`useAgentZone`) : la palette la lit sans relire le cœur.
  const roster = rosterStore.useStore((state) => state.data);
  const agents = workingAgents(knownAgents(roster), creator);

  const shell = useShell.getState;
  // Une page masquée du menu s’ouvre d’ici : après les autres, et dite « Hors menu ».
  const allSections = snapshot?.sections ?? [];
  const sections = [
    ...allSections.filter((section) => !section.hidden),
    ...allSections.filter((section) => section.hidden),
  ];
  const settingsPages = (snapshot?.settingsPages ?? []).filter((page) => !page.hidden);
  const functions = (snapshot?.functions ?? []).filter((fn) => !fn.missing);
  const conversations = listedConversations(headers)
    .sort((left, right) => right.updatedAt - left.updatedAt)
    .slice(0, 12);

  // La palette se ferme d’elle-même après un choix ; une fonction à entrée ouvre ensuite sa modale.
  const call = (fn: ResolvedFunction) => {
    if (requiredInputs(fn.input).length > 0) setInputFor(fn);
    else void runFunction(fn, {});
  };

  const icon16 = (Icon: typeof Bot) => <Icon size={16} aria-hidden="true" />;
  const nextTheme = theme === "dark" ? "light" : "dark";
  const goTo: CommandItem[] = [
    { id: "aller:agent", label: t.shell.agent, icon: icon16(Bot), onAction: () => shell().setView({ kind: "agent" }) },
    {
      id: "aller:activité",
      label: t.shell.activity,
      description: t.palette.activityDescription,
      icon: icon16(Activity),
      onAction: () => openActivity({ tab: "track" }),
    },
    {
      id: "aller:historique",
      label: t.palette.historyLabel,
      description: t.palette.historyDescription,
      icon: icon16(ScrollText),
      onAction: () => openActivity({ tab: "history" }),
    },
    ...sections.map((section) => ({
      id: `aller:section:${section.id}`,
      label: section.label,
      description: section.hidden ? t.palette.offMenu : t.palette.section,
      icon: <SectionIcon section={section} size={16} />,
      onAction: () => shell().setView({ kind: "section", id: section.id }),
    })),
    ...sections.flatMap((section) =>
      section.pages.map((page) => ({
        id: `aller:page:${page.reference}`,
        label: page.title,
        description: section.hidden || page.hidden ? `${section.label} · ${t.palette.offMenu}` : section.label,
        icon: page.icon ? <NamedIcon name={page.icon} size={16} /> : <SectionIcon section={section} size={16} />,
        onAction: () => shell().openPage(page.reference),
      })),
    ),
    ...buildSettingsTabs(t).map((tab) => ({
      id: `aller:réglages:${tab.id}`,
      label: t.palette.settingsItem(tab.label),
      icon: icon16(Settings),
      onAction: () => openSettings(tab.id),
    })),
    ...settingsPages.map((page) => ({
      id: `aller:page:${page.reference}`,
      label: t.palette.settingsItem(page.title),
      icon: <NamedIcon name={page.icon} size={16} />,
      onAction: () => shell().openPage(page.reference),
    })),
  ];
  const groups: CommandGroup[] = [
    { id: "aller", title: t.palette.goTo, items: goTo },
    {
      id: "fonctions",
      title: t.palette.runFunction,
      items: functions.map((fn) => ({
        id: `fonction:${fn.reference}`,
        label: fn.reference,
        ...(requiredInputs(fn.input).length > 0
          ? { description: t.palette.inputRequired }
          : fn.description
            ? { description: fn.description }
            : {}),
        icon: icon16(Play),
        onAction: () => call(fn),
      })),
    },
    {
      id: "agent",
      title: t.palette.agent,
      items: [
        {
          id: "agent:nouvelle",
          label: t.palette.newConversation,
          icon: icon16(MessageSquarePlus),
          onAction: () => {
            const agents = useAgents.getState();
            const conversation = agents.create();
            void agents.open(conversation.id);
            shell().setView({ kind: "agent" });
          },
        },
        // Une conversation neuve avec chaque autre agent qui travaille ici (Builder pour un profil créateur).
        ...agents
          .filter((agent) => agent.id !== ALFRED_AGENT)
          .map((agent) => ({
            id: `agent:nouvelle:${agent.id}`,
            label: t.roster.newConversationWith(agent.name),
            description: agent.mission,
            icon: icon16(MessageSquarePlus),
            onAction: () => {
              const store = useAgents.getState();
              const conversation = store.create({
                agent: agent.id,
                ...(agent.provider
                  ? { provider: agent.provider, model: agent.model ?? undefined, effort: agent.effort ?? undefined }
                  : {}),
                ...(agent.withoutAsking.includes("espace") ? { autonomy: "workspace" as const } : {}),
              });
              void store.open(conversation.id);
              shell().setView({ kind: "agent" });
            },
          })),
        ...conversations.map((conversation) => ({
          id: `agent:conversation:${conversation.id}`,
          // Un délégué se cherche par sa tâche (« ventes ») ; la précision dit de qui il est le délégué.
          label: conversationLabel(conversation),
          description: delegateRole(conversation, headers) ?? t.palette.conversation,
          icon: icon16(MessageSquare),
          onAction: () => {
            void useAgents.getState().open(conversation.id);
            shell().setView({ kind: "agent" });
          },
        })),
      ],
    },
    {
      id: "diagnostic",
      title: t.palette.diagnostic,
      items: [
        {
          id: "diagnostic:performance",
          label: t.palette.performance,
          description: t.palette.performanceDescription,
          icon: icon16(Gauge),
          onAction: () => usePalette.getState().setMonitor(true),
        },
      ],
    },
    {
      id: "apparence",
      title: t.palette.appearance,
      items: [
        {
          id: "apparence:theme",
          label: theme === "dark" ? t.palette.toLight : t.palette.toDark,
          icon: theme === "dark" ? icon16(Sun) : icon16(Moon),
          onAction: () => {
            shell().setTheme(nextTheme);
            socle.setColorScheme(nextTheme);
          },
        },
        // Chaque langue, écrite dans sa langue : elle se trouve même dans une langue qu’on ne lit pas.
        ...SOCLE_LOCALES.filter((entry) => entry.id !== locale).map((entry) => ({
          id: `apparence:langue:${entry.id}`,
          label: t.palette.language(entry.label),
          icon: icon16(Languages),
          onAction: () => void appearance().setLocale(entry.id),
        })),
        ...[...SOCLE_THEMES, ...(userThemes ?? []).flatMap((entry) => (entry.theme ? [entry.theme] : []))]
          .filter((candidate) => candidate.name !== themeName)
          .map((candidate) => ({
            id: `apparence:thème:${candidate.name}`,
            label: t.palette.theme(themeDisplayName(candidate, socleMessages(locale))),
            icon: icon16(Palette),
            onAction: () => void appearance().setThemeName(candidate.name),
          })),
      ],
    },
  ];

  return (
    <SoclePalette
      isOpen
      onOpenChange={setOpen}
      groups={groups}
      placeholder={t.palette.placeholder}
      historyKey="alfred"
    />
  );
}
