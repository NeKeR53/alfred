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
import type { AutomationItem, AutomationStep } from "./api";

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

it("garde l’agent d’une page, son document, et l’enregistre tel quel", async () => {
  render(
    <AutomationForm
      initial={item({
        kind: "agent",
        instruction: "Fais le point.",
        maxMinutes: 10,
        page: { reference: "meteo/carte", document: { id: "nov.md", title: "Novembre" } },
      })}
      functions={[]}
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /L’agent d’une page/ })).toBeChecked();
  // La page qui place ses conversations est connue par sa conversation ; son document aussi.
  expect(await screen.findAllByText("Carte")).not.toHaveLength(0);
  expect(await screen.findAllByText("Novembre")).not.toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({
      action: {
        kind: "agent",
        instruction: "Fais le point.",
        maxMinutes: 10,
        page: { reference: "meteo/carte", document: { id: "nov.md", title: "Novembre" } },
      },
    }),
  );
});

it("garde l’agent d’Alfred quand l’action ne vise pas de page", async () => {
  render(
    <AutomationForm
      initial={item({ kind: "agent", instruction: "Relance.", maxMinutes: 5 })}
      functions={[]}
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /L’agent d’Alfred/ })).toBeChecked();
  expect(screen.queryByText("Page")).toBeNull();
});

const functions = [
  { reference: "mail/lire", module: "mail", moduleName: "Mail", id: "lire", description: "", instances: [] },
];
const step = (n: number) => screen.getByRole("group", { name: `Étape ${n}` });
async function choose(user: ReturnType<typeof userEvent.setup>, scope: HTMLElement, label: RegExp, option: string) {
  await user.click(within(scope).getByRole("button", { name: label }));
  await user.click(await screen.findByRole("option", { name: option }));
}

/** Chaîne enregistrée : une fonction, une capacité d’Alfred, un agent à fiche en dernier. */
const chain: AutomationStep[] = [
  { function: "mail/lire", input: {} },
  { capability: "ai.decide", input: { text: "$prev.sujet", question: "Ce mail est-il important ?" } },
  {
    agent: { id: "mails", instruction: "Réponds à ce mail.", maxMinutes: 15 },
    input: {},
    when: "$prev.answer == true",
  },
];

it("enchaîne une fonction, une capacité d’Alfred et un agent à fiche, puis enregistre la chaîne (A-21, A-22)", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={functions} maxMinutes={120} onClose={() => undefined} />);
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
  // L’agent ne se choisit qu’à la dernière étape.
  await user.click(within(step(2)).getByRole("button", { name: /Ce que lance l’étape$/ }));
  expect(await screen.findByRole("option", { name: "Un agent" })).toHaveAttribute("aria-disabled", "true");
  await user.keyboard("{Escape}");
  await choose(user, step(3), /Ce que lance l’étape$/, "Un agent");
  await choose(user, step(3), /Agent$/, "Mails");
  await user.type(within(step(3)).getByRole("textbox", { name: /Consigne/ }), "Réponds à ce mail.");
  await user.type(within(step(3)).getByRole("textbox", { name: /Lancer seulement si/ }), "$prev.answer == true");
  expect(within(step(3)).queryByRole("checkbox", { name: "Continuer si elle échoue" })).toBeNull();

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

it("une étape ajoutée ou retirée après coup laisse l’agent en dernier (A-21)", async () => {
  const user = userEvent.setup({ delay: null });
  render(
    <AutomationForm
      initial={item({ kind: "steps", steps: chain })}
      functions={functions}
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  // Une étape ajoutée après coup vient avant l’agent, qui reste le dernier.
  await user.click(screen.getByRole("button", { name: "Ajouter une étape" }));
  expect(within(step(4)).getByRole("textbox", { name: /Consigne/ })).toHaveValue("Réponds à ce mail.");
  await user.click(screen.getByRole("button", { name: "Retirer l’étape 3" }));

  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({ action: { kind: "steps", steps: chain } }),
  );
});

it("un cœur muet : le formulaire d’une étape agent s’affiche quand même et reste enregistrable", async () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  render(
    <AutomationForm
      initial={item({
        kind: "steps",
        steps: [
          { function: "mail/lire", input: {} },
          { agent: { id: "mails", instruction: "Réponds.", maxMinutes: 10, conversation: "c-9" }, input: {} },
        ],
      })}
      functions={functions}
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  const agent = step(2);
  expect(within(agent).getByRole("textbox", { name: /Consigne/ })).toHaveValue("Réponds.");
  // Agents et conversations pas encore lus : l’agent enregistré reste visible par son identifiant.
  expect(within(agent).getByRole("button", { name: /Agent$/ })).toHaveTextContent("mails");
  expect(within(agent).getByRole("button", { name: /Conversation$/ })).toHaveTextContent("Chargement…");
  // La liste des agents n’a pas répondu : les choix d’agent le disent, au lieu de ne montrer qu’Alfred.
  expect(screen.getAllByText("Chargement des agents…")).toHaveLength(2);
  expect(screen.getByRole("button", { name: "Enregistrer" })).toBeEnabled();
});

it("choisit le responsable, lui confie les exceptions et la revue, et pose une question (A-27 à A-30)", async () => {
  const user = userEvent.setup({ delay: null });
  render(<AutomationForm functions={functions} maxMinutes={120} onClose={() => undefined} />);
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
  render(<AutomationForm functions={functions} maxMinutes={120} onClose={() => undefined} />);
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
      maxMinutes={120}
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
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /En continu/ })).toBeChecked();
});
