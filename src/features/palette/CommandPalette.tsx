/**
 * Palette de commandes : son raccourci (Cmd+K ou Ctrl+K par défaut) l’ouvre et la ferme. Elle mène à chaque page et onglet, lance les
 * fonctions de l’espace, ouvre les conversations avec l’agent et bascule le thème. La liste se recalcule à chaque
 * ouverture : une page créée par l’agent y apparaît d’elle-même. C’est `CommandPalette` de socle-ui (D-522) : on tape
 * (sans casse ni accents), les flèches parcourent, Entrée lance, et les derniers choix reviennent en tête. Une fonction
 * qui exige une entrée ouvre son propre écran, une modale, après la palette.
 */
import {
  Activity,
  AudioLines,
  Bot,
  Gauge,
  MessageSquare,
  MessageSquarePlus,
  Mic,
  Moon,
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
  CommandPalette as SoclePalette,
  TextArea,
  useSocle,
} from "socle-ui";
import { create } from "zustand";
import { Row, Stack } from "../../kit";
import { invoke } from "../../lib/native";
import type { ResolvedFunction } from "../../lib/types";
import { NamedIcon, SectionIcon } from "../../shell/icons";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { useShell } from "../../shell/store";
import { openActivity } from "../activity/open";
import { conversationLabel, delegateRole } from "../agent/conversationTree";
import { useAgents } from "../agent/store";
import { recordMeeting } from "../meetings/open";
import { openSettings, settingsTabs } from "../settings/tabs";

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
  if (result === undefined || result === null) return "Aucun résultat renvoyé.";
  const text = typeof result === "string" ? result : JSON.stringify(result, null, 1);
  return text.length > 400 ? `${text.slice(0, 399)}…` : text;
}

async function runFunction(fn: ResolvedFunction, input: unknown) {
  try {
    const result = await invoke("functions.call", { function: fn.reference, input });
    notify({
      tone: "success",
      title: `Fonction ${fn.reference} terminée`,
      description: summarize(result),
      source: "Palette de commandes",
    });
  } catch (error) {
    notify({
      tone: "error",
      title: `La fonction ${fn.reference} a échoué`,
      description: error instanceof Error ? error.message : String(error),
      source: "Palette de commandes",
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
  const formId = useId();
  const [text, setText] = useState(() => template(fn.input));
  const [error, setError] = useState<string>();
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    try {
      onRun(JSON.parse(text));
    } catch {
      setError("JSON invalide : vérifier les guillemets, virgules et accolades.");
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
            label={`Entrée de ${fn.reference}`}
            isRequired
            description={`${fn.description ? `${fn.description} ` : ""}Champs requis : ${requiredInputs(fn.input).join(", ")}. Ctrl+Entrée pour lancer.`}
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
          <Button onPress={onBack}>Retour</Button>
          <Button variant="primary" type="submit" form={formId}>
            Lancer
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
  const setInputFor = usePalette((state) => state.setInputFor);
  const setOpen = usePalette((state) => state.setOpen);
  return (
    <Modal
      isOpen
      onOpenChange={(next) => {
        if (!next) setInputFor(undefined);
      }}
      title={`Lancer ${fn.reference}`}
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
  const setOpen = usePalette((state) => state.setOpen);
  const setInputFor = usePalette((state) => state.setInputFor);
  const snapshot = useShell((state) => state.snapshot);
  const theme = useShell((state) => state.theme);
  const headers = useAgents((state) => state.headers);
  const socle = useSocle();

  const shell = useShell.getState;
  const sections = (snapshot?.sections ?? []).filter((section) => !section.hidden);
  const settingsPages = (snapshot?.settingsPages ?? []).filter((page) => !page.hidden);
  const functions = (snapshot?.functions ?? []).filter((fn) => !fn.missing);
  const conversations = headers
    .filter((header) => header.started && !header.archived)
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
    { id: "aller:agent", label: "Agent", icon: icon16(Bot), onAction: () => shell().setView({ kind: "agent" }) },
    {
      id: "aller:activité",
      label: "Activité",
      description: "Automatisations, états, tâches de fond, partages",
      icon: icon16(Activity),
      onAction: () => openActivity({ tab: "track" }),
    },
    {
      id: "aller:historique",
      label: "Activité › Historique",
      description: "Journal d’exécution",
      icon: icon16(ScrollText),
      onAction: () => openActivity({ tab: "history" }),
    },
    {
      id: "aller:réunions",
      label: "Réunions",
      description: "Enregistrements, transcriptions et comptes rendus",
      icon: icon16(AudioLines),
      onAction: () => shell().setView({ kind: "meetings" }),
    },
    ...sections.map((section) => ({
      id: `aller:section:${section.id}`,
      label: section.label,
      description: "Section",
      icon: <SectionIcon section={section} size={16} />,
      onAction: () => shell().setView({ kind: "section", id: section.id }),
    })),
    ...sections.flatMap((section) =>
      section.pages
        .filter((page) => !page.hidden)
        .map((page) => ({
          id: `aller:page:${page.reference}`,
          label: page.title,
          description: section.label,
          icon: page.icon ? <NamedIcon name={page.icon} size={16} /> : <SectionIcon section={section} size={16} />,
          onAction: () => shell().openPage(page.reference),
        })),
    ),
    ...settingsTabs.map((tab) => ({
      id: `aller:réglages:${tab.id}`,
      label: `Réglages › ${tab.label}`,
      icon: icon16(Settings),
      onAction: () => openSettings(tab.id),
    })),
    ...settingsPages.map((page) => ({
      id: `aller:page:${page.reference}`,
      label: `Réglages › ${page.title}`,
      icon: <NamedIcon name={page.icon} size={16} />,
      onAction: () => shell().openPage(page.reference),
    })),
  ];
  const groups: CommandGroup[] = [
    { id: "aller", title: "Aller à", items: goTo },
    {
      id: "fonctions",
      title: "Lancer une fonction",
      items: functions.map((fn) => ({
        id: `fonction:${fn.reference}`,
        label: fn.reference,
        ...(requiredInputs(fn.input).length > 0
          ? { description: "Entrée requise" }
          : fn.description
            ? { description: fn.description }
            : {}),
        icon: icon16(Play),
        onAction: () => call(fn),
      })),
    },
    {
      id: "agent",
      title: "Agent",
      items: [
        {
          id: "agent:nouvelle",
          label: "Nouvelle conversation",
          icon: icon16(MessageSquarePlus),
          onAction: () => {
            const agents = useAgents.getState();
            const conversation = agents.create();
            void agents.open(conversation.id);
            shell().setView({ kind: "agent" });
          },
        },
        ...conversations.map((conversation) => ({
          id: `agent:conversation:${conversation.id}`,
          // Un délégué se cherche par sa tâche (« ventes ») ; la précision dit de qui il est le délégué.
          label: conversationLabel(conversation),
          description: delegateRole(conversation, headers) ?? "Conversation",
          icon: icon16(MessageSquare),
          onAction: () => {
            void useAgents.getState().open(conversation.id);
            shell().setView({ kind: "agent" });
          },
        })),
      ],
    },
    {
      id: "réunions",
      title: "Réunions",
      items: [
        {
          id: "réunions:enregistrer",
          label: "Enregistrer une réunion",
          description: "Micro et son de l’ordinateur, transcrits en direct",
          icon: icon16(Mic),
          onAction: () => void recordMeeting(),
        },
      ],
    },
    {
      id: "diagnostic",
      title: "Diagnostic",
      items: [
        {
          id: "diagnostic:performance",
          label: "Ouvrir le moniteur de performance",
          description: "Mémoire, DOM, écouteurs, rendus par composant, temps de clic, carte graphique",
          icon: icon16(Gauge),
          onAction: () => usePalette.getState().setMonitor(true),
        },
      ],
    },
    {
      id: "apparence",
      title: "Apparence",
      items: [
        {
          id: "apparence:theme",
          label: theme === "dark" ? "Passer au thème clair" : "Passer au thème sombre",
          icon: theme === "dark" ? icon16(Sun) : icon16(Moon),
          onAction: () => {
            shell().setTheme(nextTheme);
            socle.setColorScheme(nextTheme);
          },
        },
      ],
    },
  ];

  return (
    <SoclePalette
      isOpen
      onOpenChange={setOpen}
      groups={groups}
      placeholder="Rechercher une page, une fonction ou une commande…"
      historyKey="alfred"
    />
  );
}
