import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke, onNativeEvent } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { forgetDomainStores } from "../../shell/domainStore";
import { useShell } from "../../shell/store";
import { builtInAgents } from "../roster/store";
import { AutomationForm } from "./AutomationForm";
import type { AutomationItem, AutomationStep } from "./core";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const conversations = [
  {
    id: "c-1",
    title: "Rapport de novembre",
    autonomy: "workspace",
    origin: { reference: "meteo/carte", title: "Carte", agent: true, document: { id: "nov.md", title: "Novembre" } },
  },
  { id: "c-2", title: "Autre", autonomy: "workspace" },
];

const item = (action: AutomationItem["action"]): AutomationItem => ({
  id: "point",
  name: "Point",
  action,
  summary: "",
  trigger: { kind: "script" },
  enabled: true,
  status: "active",
  problem: null,
  createdBy: "user",
  running: false,
  lastRunAt: null,
  lastStatus: null,
  lastError: null,
  lastTrigger: null,
  lastConversation: null,
  nextRunAt: null,
  scriptFile: null,
  url: null,
});

const mails = {
  id: "mails",
  name: "Mails",
  mission: "Traite les mails importants.",
  instructions: "",
  skills: [],
  triggers: [],
  builtIn: false,
  createdBy: "user",
  available: true,
  memorySource: "agent:mails",
};

beforeEach(() => {
  forgetDomainStores();
  vi.mocked(onNativeEvent).mockImplementation(() => () => undefined);
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "conversations.list") return conversations;
    if (command === "roster.list") return { agents: [...builtInAgents(), mails], creator: false };
    if (command === "automations.save") return { id: "point" };
    return null;
  });
  useShell.setState({
    snapshot: {
      path: "/espace",
      sections: [
        {
          pages: [
            { reference: "meteo/accueil", title: "Météo", agent: { instruction: "x" } },
            { reference: "meteo/notes", title: "Notes" },
          ],
        },
      ],
    } as unknown as Snapshot,
  });
});

const PROBLEM = "Elle lance un agent directement. Elle doit passer par un script.";
const stopped = (action: AutomationItem["action"]): AutomationItem => ({
  ...item(action),
  problem: PROBLEM,
  stopped: true,
});

it("une ancienne action agent se lit : sa raison, sa consigne, et rien à enregistrer (A-36)", () => {
  // Cœur muet : la lecture n’attend rien.
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  render(
    <AutomationForm
      initial={stopped({ kind: "agent", instruction: "Fais le point.", maxMinutes: 10 })}
      functions={[]}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByText(PROBLEM)).toBeInTheDocument();
  const instruction = screen.getByRole("textbox", { name: /^Consigne/ });
  expect(instruction).toHaveValue("Fais le point.");
  expect(instruction).toHaveAttribute("readonly");
  expect(screen.queryByRole("button", { name: "Enregistrer" })).toBeNull();
});

it("« Demander à Alfred » prépare le message dans son fil, sans rien envoyer (A-36)", async () => {
  const user = userEvent.setup({ delay: null });
  const onClose = vi.fn();
  const thread = { id: "c-alfred", title: "Alfred", autonomy: "workspace" };
  vi.mocked(invoke).mockImplementation(async (command: string) =>
    command === "conversations.list" ? [thread] : command === "conversations.create" ? thread : null,
  );
  render(
    <AutomationForm
      initial={stopped({
        kind: "steps",
        steps: [{ agent: { id: "mails", instruction: "Réponds.", maxMinutes: 10 }, input: {} }],
      })}
      functions={[]}
      onClose={onClose}
    />,
  );
  expect(screen.getByRole("textbox", { name: /^Consigne/ })).toHaveValue("Réponds.");
  await user.click(screen.getByRole("button", { name: "Demander à Alfred" }));
  await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
  const commands = vi.mocked(invoke).mock.calls.map(([command]) => command);
  expect(commands).not.toContain("agent.send");
  expect(commands).not.toContain("automations.save");
});

const functions = [
  { reference: "mail/lire", module: "mail", moduleName: "Mail", id: "lire", description: "", instances: [] },
];
const step = (n: number) => screen.getByRole("group", { name: `Étape ${n}` });
async function choose(user: ReturnType<typeof userEvent.setup>, scope: HTMLElement, label: RegExp, option: string) {
  await user.click(within(scope).getByRole("button", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

/** Chaîne enregistrée : une fonction, puis une capacité d’Alfred sous condition. */
const chain: AutomationStep[] = [
  { function: "mail/lire", input: {} },
  { capability: "ai.decide", input: { text: "$prev.sujet", question: "Ce mail est-il important ?" } },
  { capability: "shell.notify", input: { title: "Mail important" }, when: "$prev.answer == true" },
];

it("enchaîne une fonction, une capacité d’Alfred et une notification, sans agent possible (A-22, A-36)", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={functions} onClose={() => undefined} />);
  await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Mails importants");
  await choose(user, step(1), /Fonction$/, "lire");

  await user.click(screen.getByRole("button", { name: "Ajouter une étape" }));
  await choose(user, step(2), /Ce que lance l’étape$/, "Une capacité d’Alfred");
  await choose(user, step(2), /Capacité$/, "Décider oui ou non (ai.decide)");
  // L’entrée vide reçoit l’exemple de la capacité.
  expect(within(step(2)).getByRole("textbox", { name: /Entrée/ })).toHaveValue(
    '{\n  "text": "$prev.sujet",\n  "question": "Ce mail est-il important ?"\n}',
  );

  await user.click(screen.getByRole("button", { name: "Ajouter une étape" }));
  await user.click(within(step(3)).getByRole("button", { name: /Ce que lance l’étape$/ }));
  await screen.findByRole("option", { name: "Une capacité d’Alfred" });
  expect(screen.queryByRole("option", { name: "Un agent" })).toBeNull();
  await user.keyboard("{Escape}");
  await choose(user, step(3), /Ce que lance l’étape$/, "Une capacité d’Alfred");
  await choose(user, step(3), /Capacité$/, "Notifier (shell.notify)");
  await user.clear(within(step(3)).getByRole("textbox", { name: /Entrée/ }));
  await user.type(within(step(3)).getByRole("textbox", { name: /Entrée/ }), '{{"title":"Mail important"}');
  await user.type(within(step(3)).getByRole("textbox", { name: /Lancer seulement si/ }), "$prev.answer == true");

  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({
      name: "Mails importants",
      action: {
        kind: "steps",
        steps: chain,
      },
    }),
  );
});

it("ne propose ni action agent ni appel au modèle en première étape (A-36)", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={functions} onClose={() => undefined} />);
  expect(screen.queryByRole("radio", { name: /^(Un agent|L’agent)/ })).toBeNull();
  await choose(user, step(1), /Ce que lance l’étape$/, "Une capacité d’Alfred");
  await user.click(within(step(1)).getByRole("button", { name: /Capacité$/ }));
  expect(await screen.findByRole("option", { name: "Décider oui ou non (ai.decide)" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
});

it("choisit le responsable, lui confie les exceptions et la revue, et pose une question (A-27 à A-30)", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={functions} onClose={() => undefined} />);
  await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Ticket depuis un mail");
  await choose(user, step(1), /Ce que lance l’étape$/, "Une question à l’utilisateur");
  await user.type(within(step(1)).getByRole("textbox", { name: /Question/ }), "Je crée le ticket ?");
  await user.type(within(step(1)).getByRole("textbox", { name: /Choix, un par ligne/ }), "Créer{Enter}Ignorer");
  // Une question n’a pas d’entrée JSON.
  expect(within(step(1)).queryByRole("textbox", { name: /Entrée/ })).toBeNull();

  const supervision = screen.getByRole("group", { name: "Agent responsable" });
  expect(within(supervision).getByRole("button", { name: /Responsable$/ })).toHaveTextContent("Alfred");
  await choose(user, supervision, /Responsable$/, "Mails");
  await user.click(within(supervision).getByRole("checkbox", { name: /^Confier les exceptions à Mails/ }));
  await user.type(within(supervision).getByRole("textbox", { name: /Exception aussi si/ }), "$steps.1.choice == 2");
  await choose(user, supervision, /Revue par l’agent/, "Chaque semaine");
  await user.click(within(supervision).getByRole("checkbox", { name: /^Me prévenir quand elle agit/ }));

  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({
      owner: "mails",
      supervision: { exceptions: true, exceptionIf: "$steps.1.choice == 2", review: "weekly", notify: true },
      action: {
        kind: "steps",
        steps: [{ ask: { question: "Je crée le ticket ?", choices: ["Créer", "Ignorer"], maxMinutes: 60 }, input: {} }],
      },
    }),
  );
});

it("sans choix, le responsable montré est Alfred, aucun n’est envoyé et rien n’est confié", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={functions} onClose={() => undefined} />);
  await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Relevé");
  await choose(user, step(1), /Fonction$/, "lire");
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({ owner: null, supervision: {} }),
  );
});

it("« En continu » se choisit comme les autres et s’enregistre sans réglage", async () => {
  const user = userEvent.setup();
  render(
    <AutomationForm
      initial={item({ kind: "steps", steps: [chain[0] as AutomationStep] })}
      functions={functions as never}
      onClose={() => undefined}
    />,
  );
  await user.click(screen.getByRole("radio", { name: /En continu/ }));
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({ trigger: { kind: "continuous" } }),
  );
});

it("une automatisation « En continu » rouvre sur ce choix", () => {
  render(
    <AutomationForm
      initial={{ ...item({ kind: "steps", steps: [chain[0] as AutomationStep] }), trigger: { kind: "continuous" } }}
      functions={functions as never}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /En continu/ })).toBeChecked();
});

const agendaScripts = [
  ...functions,
  {
    reference: "mails/scripts/agenda.ts",
    module: "agent:mails",
    moduleName: "Mails",
    id: "scripts/agenda.ts",
    description: "",
    instances: [],
  },
];
const saved = () => vi.mocked(invoke).mock.calls.find(([command]) => command === "automations.save")?.[1];

it("enregistre « Selon l’agenda » : la source d’un agent, avant ou après, et les filtres (A-38)", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={agendaScripts} onClose={() => undefined} />);
  await user.type(screen.getByRole("textbox", { name: /Nom/ }), "Avant la réunion");
  await choose(user, step(1), /Fonction$/, "lire");
  await user.click(screen.getByRole("radio", { name: /Selon l’agenda/ }));
  expect(screen.getByRole("button", { name: "Enregistrer" })).toBeDisabled();
  await user.click(screen.getByRole("button", { name: /Source d’agenda$/ }));
  // Les scripts d’agent seulement : une fonction de module n’est pas une source.
  expect(screen.queryByRole("option", { name: "lire" })).toBeNull();
  await user.click(await screen.findByRole("option", { name: "scripts/agenda.ts" }));
  await user.click(screen.getByRole("checkbox", { name: "Avec invités seulement" }));
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(saved()).toMatchObject({
    trigger: { kind: "calendar", source: "mails/scripts/agenda.ts", minutes: -10, withGuests: true },
  });
});

it("une « Une seule fois » inchangée garde son instant exact (A-37)", async () => {
  const user = userEvent.setup({ delay: null });
  const at = "2027-01-05T08:50:00Z";
  render(
    <AutomationForm
      initial={{
        ...item({ kind: "steps", steps: [{ function: "mail/lire", input: {} }] }),
        trigger: { kind: "once", at },
      }}
      functions={functions}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /Une seule fois/ })).toBeChecked();
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(saved()).toMatchObject({ trigger: { kind: "once", at } });
});
