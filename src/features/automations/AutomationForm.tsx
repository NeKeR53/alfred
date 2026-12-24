/**
 * Formulaire d’une automatisation de l’espace (voir docs/automatisations.md) : un déclencheur (planning cron, appel
 * HTTP local, script, un état qui change) lance une action (des fonctions dans l’ordre, un script, ou une
 * conversation avec l’agent). Il s’ouvre en modale depuis la page Activité.
 */
import { useEffect, useState } from "react";
import {
  Alert,
  Button,
  Checkbox,
  Fieldset,
  Modal,
  NumberField,
  RadioButtonGroup,
  Select,
  TextArea,
  TextInput,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { conversationLabel } from "../agent/agentLabel";
import { appliedAutonomy } from "../agent/autonomy";
import type { ConversationHeader } from "../agent/model";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/store";
import {
  type AutomationAction,
  type AutomationDraft,
  type AutomationFunction,
  type AutomationItem,
  type AutomationReview,
  type AutomationStep,
  type AutomationSupervision,
  type AutomationTrigger,
  type ConversationChoice,
  type DeclaredState,
  listConversations,
  listDeclaredStates,
  MAX_ASK_MINUTES,
  newAutomationScript,
  STEP_CAPABILITIES,
  type StepAgent,
  saveAutomation,
} from "./api";

const NONE = "__aucun__";
/** Préfixe de l’agent d’une page dans le choix de l’agent d’une étape. */
const PAGE = "page:";

/**
 * Ce que lance une étape : une fonction, une capacité d’Alfred (A-22), une question à l’utilisateur (A-30) ou un agent
 * (A-21, en dernier).
 */
type StepKind = "function" | "capability" | "ask" | "agent";

const REVIEWS: readonly AutomationReview[] = ["never", "daily", "weekly"];

/** Une étape telle que le formulaire la tient : l’entrée en texte JSON. */
interface StepDraft {
  key: string;
  kind: StepKind;
  function: string | null;
  capability: string | null;
  /** Agent visé : `alfred`, l’identifiant d’une fiche, ou `page:module/page`. */
  agent: string;
  instruction: string;
  minutes: number | null;
  /** Conversation existante visée ; `NONE` : une conversation neuve à chaque passage. */
  conversation: string;
  /** Document gardé tel quel d’une étape agent de page (choisi par l’agent ou la CLI). */
  document?: { id: string; title?: string };
  /** Question à l’utilisateur (A-30) : la question, les choix (un par ligne), le contenu à montrer, l’attente. */
  question: string;
  choices: string;
  showLabel: string;
  showBody: string;
  waitMinutes: number | null;
  instance: string;
  input: string;
  when: string;
  stopIf: string;
  continueOnError: boolean;
}

const newStep = (): StepDraft => ({
  key: crypto.randomUUID(),
  kind: "function",
  function: null,
  capability: null,
  agent: ALFRED_AGENT,
  instruction: "",
  minutes: 15,
  conversation: NONE,
  question: "",
  choices: "",
  showLabel: "",
  showBody: "",
  waitMinutes: 60,
  instance: NONE,
  input: "{}",
  when: "",
  stopIf: "",
  continueOnError: false,
});

function stepDraft(step: AutomationStep): StepDraft {
  const agent = step.agent;
  return {
    ...newStep(),
    kind: step.capability ? "capability" : step.ask ? "ask" : agent ? "agent" : "function",
    function: step.function ?? null,
    capability: step.capability ?? null,
    agent: agent?.page ? `${PAGE}${agent.page.reference}` : (agent?.id ?? ALFRED_AGENT),
    instruction: agent?.instruction ?? "",
    minutes: agent?.maxMinutes ?? 15,
    conversation: agent?.conversation ?? NONE,
    ...(agent?.page?.document ? { document: agent.page.document } : {}),
    question: step.ask?.question ?? "",
    choices: step.ask?.choices.join("\n") ?? "",
    showLabel: step.ask?.show?.label ?? "",
    showBody: step.ask?.show?.body ?? "",
    waitMinutes: step.ask?.maxMinutes ?? 60,
    instance: step.instance ?? NONE,
    input: JSON.stringify(step.input ?? {}, null, 2),
    when: step.when ?? "",
    stopIf: step.stopIf ?? "",
    continueOnError: step.onError === "continue",
  };
}

/** L’étape telle que le cœur la range ; `undefined` tant qu’il lui manque un champ requis. */
function builtStep(step: StepDraft, input: Record<string, unknown>): AutomationStep | undefined {
  const when = step.when.trim() ? { when: step.when.trim() } : {};
  const after = {
    ...(step.stopIf.trim() ? { stopIf: step.stopIf.trim() } : {}),
    ...(step.continueOnError ? { onError: "continue" as const } : {}),
  };
  if (step.kind === "capability")
    return step.capability ? { capability: step.capability, input, ...when, ...after } : undefined;
  if (step.kind === "ask") {
    const choices = step.choices
      .split("\n")
      .map((choice) => choice.trim())
      .filter(Boolean);
    if (!step.question.trim() || choices.length === 0 || !step.waitMinutes) return undefined;
    const show =
      step.showLabel.trim() && step.showBody.trim()
        ? { show: { label: step.showLabel.trim(), body: step.showBody.trim() } }
        : {};
    return {
      ask: { question: step.question.trim(), choices, ...show, maxMinutes: step.waitMinutes },
      input: {},
      ...when,
      ...(step.stopIf.trim() ? { stopIf: step.stopIf.trim() } : {}),
    };
  }
  if (step.kind === "agent") {
    if (!step.instruction.trim() || !step.minutes) return undefined;
    const page = step.agent.startsWith(PAGE) ? step.agent.slice(PAGE.length) : null;
    const conversation = step.conversation !== NONE ? step.conversation : null;
    const agent: StepAgent = {
      ...(page || step.agent === ALFRED_AGENT ? {} : { id: step.agent }),
      instruction: step.instruction.trim(),
      maxMinutes: step.minutes,
      ...(conversation ? { conversation } : {}),
      ...(page
        ? { page: { reference: page, ...(step.document && !conversation ? { document: step.document } : {}) } }
        : {}),
    };
    // Une étape agent est la dernière : ni arrêt après elle, ni suite à son échec.
    return { agent, input, ...when };
  }
  if (!step.function) return undefined;
  return {
    function: step.function,
    input,
    ...(step.instance !== NONE ? { instance: step.instance } : {}),
    ...when,
    ...after,
  };
}

/** Conversations qu’une étape agent peut viser : celles de l’agent choisi. */
function stepConversations(choices: ConversationChoice[] | undefined, agent: string, current: string) {
  const page = agent.startsWith(PAGE) ? agent.slice(PAGE.length) : null;
  return (choices ?? [])
    .filter((choice) => !choice.archived || choice.id === current)
    .filter((choice) =>
      page
        ? choice.origin?.agent === true && choice.origin.reference === page
        : !choice.origin?.agent && (choice.agent ?? ALFRED_AGENT) === agent,
    );
}

/** Lit une entrée JSON : un objet, sans la clé réservée `event`. */
function parseInput(text: string): { value?: Record<string, unknown>; error?: string } {
  const t = messages().automations;
  try {
    const value: unknown = JSON.parse(text.trim() || "{}");
    if (value === null || typeof value !== "object" || Array.isArray(value)) return { error: t.inputNotObject };
    if ("event" in value) return { error: t.inputReserved };
    return { value: value as Record<string, unknown> };
  } catch {
    return { error: t.inputUnreadable };
  }
}

/**
 * Formulaire de création ou de modification, en modale. `preset` préremplit une création (nom et étapes). Après
 * l’enregistrement, le cœur émet `automations:changed` : le store relit, le formulaire ne relit rien.
 */
/** Pages avec un agent : celles qui le déclarent dans module.json, et celles qui ont déjà placé une conversation. */
function agentPagesOf(
  snapshot: Snapshot | null | undefined,
  conversations: ConversationChoice[] | undefined,
  pageRef: string | null,
) {
  const titles = new Map<string, string>();
  for (const section of snapshot?.sections ?? [])
    for (const page of section.pages) if (page.agent) titles.set(page.reference, page.title);
  for (const choice of conversations ?? [])
    if (choice.origin?.agent && !titles.has(choice.origin.reference))
      titles.set(choice.origin.reference, choice.origin.title);
  if (pageRef && !titles.has(pageRef)) titles.set(pageRef, pageRef);
  return [...titles].map(([id, label]) => ({ id, label })).sort((a, b) => a.label.localeCompare(b.label));
}

/** Documents de la page qui ont une conversation, le plus récent d’abord (la liste vient triée du cœur). */
function pageDocumentsOf(
  conversations: ConversationChoice[] | undefined,
  pageRef: string | null,
  action: AutomationAction | undefined,
  documentId: string,
) {
  const found = new Map<string, string>();
  for (const choice of conversations ?? [])
    if (choice.origin?.agent && choice.origin.reference === pageRef && choice.origin.document)
      if (!found.has(choice.origin.document.id)) found.set(choice.origin.document.id, choice.origin.document.title);
  const saved = action?.kind === "agent" ? action.page?.document : undefined;
  if (saved && saved.id === documentId && !found.has(saved.id)) found.set(saved.id, saved.title ?? saved.id);
  return [...found].map(([id, label]) => ({ id, label }));
}

/** Fonctions proposées pour une étape, par module. */
function functionSections(functions: AutomationFunction[]) {
  const byModule = new Map<string, { title: string; options: Array<{ id: string; label: string }> }>();
  for (const fn of functions) {
    const section = byModule.get(fn.module) ?? { title: fn.moduleName, options: [] };
    section.options.push({ id: fn.reference, label: fn.description ? `${fn.id} — ${fn.description}` : fn.id });
    byModule.set(fn.module, section);
  }
  return [...byModule.values()];
}

/**
 * Champs d’une étape. Un composant à part : une touche dans un champ ne redessine que ce champ, pas ceux de toutes les
 * étapes (React Compiler ne garde rien dans le `map` du formulaire).
 */
function StepFields({
  step,
  index,
  last,
  removable,
  inputError,
  functions,
  sections,
  agentTargets,
  agentsKnown,
  conversations,
  maxMinutes,
  update,
  remove,
}: {
  step: StepDraft;
  index: number;
  last: boolean;
  removable: boolean;
  inputError: string | undefined;
  functions: AutomationFunction[];
  sections: ReturnType<typeof functionSections>;
  agentTargets: (current: string) => Array<{ id: string; label: string }>;
  agentsKnown: boolean;
  conversations: ConversationChoice[] | undefined;
  maxMinutes: number;
  update: (key: string, patch: Partial<StepDraft>) => void;
  remove: (key: string) => void;
}) {
  const t = useT().automations;
  const accounts = functions.find((fn) => fn.reference === step.function)?.instances ?? [];
  const n = index + 1;
  return (
    <>
      <Fieldset legend={t.step(n)}>
        <Select
          label={t.stepKind}
          isRequired
          options={[
            { id: "function", label: t.stepKindFunction },
            { id: "capability", label: t.stepKindCapability },
            { id: "ask", label: t.stepKindAsk },
            // A-21 : un seul agent, en dernier.
            { id: "agent", label: t.stepKindAgent, isDisabled: !last && step.kind !== "agent" },
          ]}
          value={step.kind}
          onChange={(id) =>
            update(step.key, {
              kind: (id ?? "function") as StepKind,
              ...(id === "agent" ? { stopIf: "", continueOnError: false } : {}),
            })
          }
          description={last ? undefined : t.stepKindAgentLast}
        />
        {step.kind === "function" ? (
          <Select
            label={t.function}
            isRequired
            options={sections}
            value={step.function}
            onChange={(id) => update(step.key, { function: id, instance: NONE })}
            description={functions.length === 0 ? t.noFunction : undefined}
          />
        ) : null}
        {step.kind === "function" && accounts.length > 0 ? (
          <Select
            label={t.account}
            description={t.accountDescription}
            options={[
              { id: NONE, label: t.noAccount },
              ...accounts.map((account) => ({ id: account.id, label: account.label })),
            ]}
            value={step.instance}
            onChange={(id) => update(step.key, { instance: id ?? NONE })}
          />
        ) : null}
        {step.kind === "capability" ? (
          <Select
            label={t.capability}
            isRequired
            options={STEP_CAPABILITIES.map((id) => ({ id, label: t.capabilities[id].label }))}
            value={step.capability}
            onChange={(id) => {
              const example = id ? t.capabilities[id as (typeof STEP_CAPABILITIES)[number]]?.example : undefined;
              // Une entrée encore vide reçoit l’exemple de la capacité : ses champs requis, prêts à remplir.
              update(step.key, {
                capability: id,
                ...(example && step.input.trim().replace(/\s/g, "") === "{}" ? { input: example } : {}),
              });
            }}
            description={
              step.capability
                ? t.capabilities[step.capability as (typeof STEP_CAPABILITIES)[number]]?.description
                : t.capabilityDescription
            }
          />
        ) : null}
        {step.kind === "ask" ? (
          <>
            <TextInput
              label={t.askQuestion}
              isRequired
              value={step.question}
              onChange={(value) => update(step.key, { question: value })}
              placeholder={t.askQuestionPlaceholder}
              description={t.askQuestionDescription}
            />
            <TextArea
              label={t.askChoices}
              isRequired
              value={step.choices}
              onChange={(value) => update(step.key, { choices: value })}
              minRows={2}
              description={t.askChoicesDescription}
            />
            <TextInput
              label={t.askShowLabel}
              value={step.showLabel}
              onChange={(value) => update(step.key, { showLabel: value })}
            />
            <TextArea
              label={t.askShowBody}
              value={step.showBody}
              onChange={(value) => update(step.key, { showBody: value })}
              minRows={2}
              description={t.askShowDescription}
            />
            <NumberField
              label={t.askMinutes}
              unit={t.minutesUnit}
              isRequired
              minValue={1}
              maxValue={MAX_ASK_MINUTES}
              value={step.waitMinutes}
              onChange={(value) => update(step.key, { waitMinutes: value })}
              description={t.askMinutesDescription}
            />
          </>
        ) : null}
        {step.kind === "agent" ? (
          <>
            <Select
              label={t.stepAgent}
              isRequired
              options={agentTargets(step.agent)}
              value={step.agent}
              onChange={(id) => update(step.key, { agent: id ?? ALFRED_AGENT, conversation: NONE })}
              description={agentsKnown ? t.stepAgentDescription : t.agentsLoading}
            />
            <TextArea
              label={t.instruction}
              isRequired
              value={step.instruction}
              onChange={(value) => update(step.key, { instruction: value })}
              minRows={3}
              placeholder={t.stepInstructionPlaceholder}
              description={t.stepInstructionDescription}
            />
            <NumberField
              label={t.maxDuration}
              unit={t.minutesUnit}
              isRequired
              minValue={1}
              maxValue={maxMinutes}
              value={step.minutes}
              onChange={(value) => update(step.key, { minutes: value })}
              description={step.conversation !== NONE ? t.maxDurationExisting : t.maxDurationNew}
            />
            <Select
              label={t.conversation}
              isRequired
              placeholder={conversations ? t.choose : t.loading}
              options={[
                { id: NONE, label: t.newConversationOption },
                ...stepConversations(conversations, step.agent, step.conversation).map((choice) => ({
                  id: choice.id,
                  label: choice.autonomy === "strict" ? t.asksEachAction(choice.title) : choice.title,
                  isDisabled: choice.autonomy === "strict" && choice.id !== step.conversation,
                })),
              ]}
              value={step.conversation}
              onChange={(id) => update(step.key, { conversation: id ?? NONE })}
              description={t.stepConversationDescription}
            />
          </>
        ) : null}
        {step.kind !== "ask" ? (
          <TextArea
            label={step.kind === "agent" ? t.stepAgentData : t.input}
            value={step.input}
            onChange={(value) => update(step.key, { input: value })}
            minRows={2}
            error={inputError}
            description={
              step.kind === "agent"
                ? t.stepAgentDataDescription
                : index === 0
                  ? t.inputFirstDescription
                  : t.inputNextDescription
            }
          />
        ) : null}
        <TextInput
          label={t.when}
          value={step.when}
          onChange={(value) => update(step.key, { when: value })}
          placeholder={index === 0 ? t.whenFirstPlaceholder : t.whenNextPlaceholder}
          description={t.whenDescription}
        />
        {step.kind !== "agent" ? (
          <TextInput
            label={t.stopIf}
            value={step.stopIf}
            onChange={(value) => update(step.key, { stopIf: value })}
            placeholder={t.stopIfPlaceholder}
          />
        ) : null}
        {step.kind !== "agent" && step.kind !== "ask" ? (
          <Checkbox
            isSelected={step.continueOnError}
            onChange={(value) => update(step.key, { continueOnError: value })}
          >
            {t.continueOnError}
          </Checkbox>
        ) : null}
      </Fieldset>
      {removable ? (
        <Button size="sm" variant="subtle" onPress={() => remove(step.key)}>
          {t.removeStep(n)}
        </Button>
      ) : null}
    </>
  );
}

export function AutomationForm({
  initial,
  preset,
  functions,
  maxMinutes,
  onClose,
}: {
  initial?: AutomationItem;
  preset?: { name: string; steps: AutomationStep[] };
  functions: AutomationFunction[];
  maxMinutes: number;
  onClose: () => void;
}) {
  const t = useT().automations;
  const action = initial?.action;
  const [name, setName] = useState(initial?.name ?? preset?.name ?? "");
  const [actionKind, setActionKind] = useState<AutomationAction["kind"]>(action?.kind ?? "steps");
  const [steps, setSteps] = useState<StepDraft[]>(
    action?.kind === "steps" && action.steps.length > 0
      ? action.steps.map(stepDraft)
      : !initial && preset && preset.steps.length > 0
        ? preset.steps.map(stepDraft)
        : [newStep()],
  );
  const [script, setScript] = useState<string | null>(action?.kind === "script" ? action.function : null);
  const [scriptFile, setScriptFile] = useState<string | null>(initial?.scriptFile ?? null);
  const [instruction, setInstruction] = useState(action?.kind === "agent" ? action.instruction : "");
  const [minutes, setMinutes] = useState<number | null>(action?.kind === "agent" ? action.maxMinutes : 15);
  const [target, setTarget] = useState<"new" | "existing">(
    action?.kind === "agent" && action.conversation ? "existing" : "new",
  );
  const [conversation, setConversation] = useState<string | null>(
    action?.kind === "agent" ? (action.conversation ?? null) : null,
  );
  // Agent d’une page : la page, et le document d’une conversation neuve.
  const [agentOf, setAgentOf] = useState<"space" | "page">(action?.kind === "agent" && action.page ? "page" : "space");
  const [pageRef, setPageRef] = useState<string | null>(
    action?.kind === "agent" ? (action.page?.reference ?? null) : null,
  );
  const [documentId, setDocumentId] = useState<string>(
    action?.kind === "agent" ? (action.page?.document?.id ?? NONE) : NONE,
  );
  const [listed, setConversations] = useState<ConversationChoice[]>();
  // Étape agent (A-21) : ses conversations et ses agents ne se lisent qu’une fois l’étape choisie.
  const agentStep = actionKind === "steps" && steps.some((step) => step.kind === "agent");
  useEffect(() => {
    const needed = actionKind === "agent" ? target === "existing" || agentOf === "page" : agentStep;
    if (!needed || listed) return;
    listConversations().then(setConversations, () => setConversations([]));
  }, [actionKind, target, agentOf, agentStep, listed]);
  // Agents : ceux d’une étape agent, et le responsable (A-27). Tant que la liste n’a pas répondu, les choix le disent.
  useRetain(rosterStore);
  const roster = rosterStore.useStore((state) => state.data);
  // Avec le mode réellement appliqué : celui de la fiche de l’agent, s’il n’est pas choisi dans la conversation (AP-100).
  const conversations = listed?.map((choice) => ({
    ...choice,
    title: conversationLabel(choice as ConversationHeader, knownAgents(roster)),
    autonomy: appliedAutonomy(choice as ConversationHeader, knownAgents(roster)),
  }));
  // Sans choix (`null`), le responsable est celui du cœur : l’agent à fiche de l’étape agent, sinon Alfred (A-27).
  const [chosenOwner, setOwner] = useState<string | null>(initial?.ownerSet ?? null);
  const launched =
    actionKind === "steps"
      ? steps.find((step) => step.kind === "agent" && !step.agent.startsWith(PAGE))?.agent
      : undefined;
  // Une action agent garde le responsable que le cœur a déduit (la fiche qui la prend pour déclencheur).
  const owner = chosenOwner ?? launched ?? (actionKind === "agent" ? initial?.owner : undefined) ?? ALFRED_AGENT;
  const [supervision, setSupervision] = useState<AutomationSupervision>(initial?.supervision ?? {});
  const superviseWith = (patch: Partial<AutomationSupervision>) =>
    setSupervision((current) => ({ ...current, ...patch }));
  const snapshot = useShell((state) => state.snapshot);
  // Pages avec un agent : celles qui le déclarent dans module.json, et celles qui ont déjà placé une conversation.
  const agentPages = agentPagesOf(snapshot, conversations, pageRef);
  // Documents de la page qui ont une conversation, le plus récent d’abord (la liste vient triée du cœur).
  const pageDocuments = pageDocumentsOf(conversations, pageRef, action, documentId);
  const chosenDocument = pageDocuments.find((document) => document.id === documentId);
  /** Agents à fiche validés : ils peuvent être lancés par une étape, ou répondre d’une automatisation. */
  const fiches = knownAgents(roster)
    .filter((agent) => !agent.builtIn && !agent.error)
    .map((agent) => ({ id: agent.id, label: agent.name }));
  /** Responsables possibles : Alfred et les agents à fiche ; un responsable enregistré qui n’y est plus reste visible. */
  const owners = [{ id: ALFRED_AGENT, label: "Alfred" }, ...fiches];
  if (!owners.some((option) => option.id === owner)) owners.push({ id: owner, label: owner });
  const ownerName = owners.find((option) => option.id === owner)?.label ?? owner;
  /** Agents qu’une étape peut lancer : Alfred, les agents à fiche validés, puis les agents des pages. */
  const agentTargets = (current: string) => {
    const pages = agentPagesOf(snapshot, conversations, null).map((page) => ({
      id: `${PAGE}${page.id}`,
      label: t.stepPageAgentOption(page.label),
    }));
    const options = [{ id: ALFRED_AGENT, label: "Alfred" }, ...fiches, ...pages];
    // Un agent enregistré qui n’est plus dans la liste reste visible : le cœur dit pourquoi l’automatisation est à
    // corriger.
    if (!options.some((option) => option.id === current))
      options.push({
        id: current,
        label: current.startsWith(PAGE) ? t.stepPageAgentOption(current.slice(PAGE.length)) : current,
      });
    return options;
  };
  const [kind, setKind] = useState<AutomationTrigger["kind"]>(initial?.trigger.kind ?? "cron");
  const [cron, setCron] = useState(initial?.trigger.kind === "cron" ? initial.trigger.cron : "0 8 * * 1-5");
  // Déclencheur « un état change » : l’état suivi et ses paramètres (A-19).
  const [watched, setWatched] = useState<string | null>(
    initial?.trigger.kind === "state" ? initial.trigger.state : null,
  );
  const [watchedParams, setWatchedParams] = useState<Record<string, string>>(
    initial?.trigger.kind === "state"
      ? Object.fromEntries(
          Object.entries(initial.trigger.params ?? {}).map(([name, value]) => [
            name,
            typeof value === "string" ? value : JSON.stringify(value),
          ]),
        )
      : {},
  );
  const [declaredStates, setDeclaredStates] = useState<DeclaredState[]>();
  useEffect(() => {
    if (kind !== "state" || declaredStates) return;
    listDeclaredStates().then(setDeclaredStates, () => setDeclaredStates([]));
  }, [kind, declaredStates]);
  const watchedState = declaredStates?.find((declared) => declared.name === watched);
  const [enabled, setEnabled] = useState(initial ? initial.enabled : true);
  const [busy, setBusy] = useState(false);
  const [creating, setCreating] = useState<"python" | "ts">();
  const [error, setError] = useState<string>();

  const sections = functionSections(functions);

  const update = (key: string, patch: Partial<StepDraft>) =>
    setSteps((current) => current.map((step) => (step.key === key ? { ...step, ...patch } : step)));
  const remove = (key: string) => setSteps((current) => current.filter((other) => other.key !== key));
  const parsedSteps = steps.map((step) => parseInput(step.input));

  const built = ((): AutomationAction | undefined => {
    if (actionKind === "steps") {
      if (parsedSteps.some((parsed) => parsed.error)) return undefined;
      const made = steps.map((step, index) => builtStep(step, parsedSteps[index]?.value ?? {}));
      if (made.some((step) => !step)) return undefined;
      return { kind: "steps", steps: made as AutomationStep[] };
    }
    if (actionKind === "script") return script ? { kind: "script", function: script } : undefined;
    if (!instruction.trim() || !minutes) return undefined;
    if (target === "existing" && !conversation) return undefined;
    if (agentOf === "page" && !pageRef) return undefined;
    return {
      kind: "agent",
      instruction: instruction.trim(),
      maxMinutes: minutes,
      ...(target === "existing" && conversation ? { conversation } : {}),
      ...(agentOf === "page" && pageRef
        ? {
            page: {
              reference: pageRef,
              ...(target === "new" && chosenDocument
                ? { document: { id: chosenDocument.id, title: chosenDocument.label } }
                : {}),
            },
          }
        : {}),
    };
  })();

  const createScript = async (runtime: "python" | "ts") => {
    setCreating(runtime);
    setError(undefined);
    const attempt = async () => {
      const made = await newAutomationScript(name.trim() || "script", runtime);
      setScript(made.reference);
      setScriptFile(made.file);
      notify({ title: t.scriptCreated, description: made.file, tone: "success" });
    };
    await attempt().catch((failure) => {
      setError(errorMessage(failure));
    });
    setCreating(undefined);
  };

  const submit = async () => {
    if (!name.trim() || !built) return;
    const params = Object.fromEntries(
      (watchedState?.params ?? [])
        .map((param) => [param, (watchedParams[param] ?? "").trim()] as const)
        .filter(([, value]) => value !== ""),
    );
    const trigger: AutomationTrigger =
      kind === "cron"
        ? { kind, cron: cron.trim() }
        : kind === "state"
          ? { kind, state: watched ?? "", ...(Object.keys(params).length > 0 ? { params } : {}) }
          : { kind };
    const exceptionIf = supervision.exceptionIf?.trim();
    const draft: AutomationDraft = {
      ...(initial ? { id: initial.id } : {}),
      name: name.trim(),
      action: built,
      trigger,
      enabled,
      owner: chosenOwner,
      supervision: {
        ...(supervision.exceptions ? { exceptions: true, ...(exceptionIf ? { exceptionIf } : {}) } : {}),
        ...(supervision.review && supervision.review !== "never" ? { review: supervision.review } : {}),
        ...(supervision.notify ? { notify: true } : {}),
      },
    };
    setBusy(true);
    setError(undefined);
    const attempt = async () => {
      await saveAutomation(draft);
      notify({ title: initial ? t.modified : t.created, tone: "success" });
      onClose();
    };
    await attempt().catch((failure) => {
      setError(errorMessage(failure));
    });
    setBusy(false);
  };

  return (
    <Modal
      isOpen
      size="lg"
      title={initial ? t.editTitle(initial.name) : t.newTitle}
      description={t.formDescription}
      isBusy={busy}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button isDisabled={busy} onPress={onClose}>
            {t.cancel}
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            isDisabled={!name.trim() || !built || (kind === "cron" && !cron.trim()) || (kind === "state" && !watched)}
            onPress={() => void submit()}
          >
            {t.save}
          </Button>
        </>
      }
    >
      {error ? (
        <Alert tone="danger" announce>
          {error}
        </Alert>
      ) : null}
      <TextInput label={t.name} isRequired autoFocus value={name} onChange={setName} placeholder={t.namePlaceholder} />
      <RadioButtonGroup
        label={t.action}
        isRequired
        value={actionKind}
        onChange={(value) => setActionKind((value ?? "steps") as AutomationAction["kind"])}
      >
        <RadioButtonGroup.Option value="steps" description={t.stepsDescription}>
          {t.stepsOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="script" description={t.scriptDescription}>
          {t.scriptOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="agent" description={t.agentDescription}>
          {t.agentOption}
        </RadioButtonGroup.Option>
      </RadioButtonGroup>
      {actionKind === "steps"
        ? steps.map((step, index) => (
            <StepFields
              key={step.key}
              step={step}
              index={index}
              last={index === steps.length - 1}
              removable={steps.length > 1}
              inputError={parsedSteps[index]?.error}
              functions={functions}
              sections={sections}
              agentTargets={agentTargets}
              agentsKnown={Boolean(roster)}
              conversations={conversations}
              maxMinutes={maxMinutes}
              update={update}
              remove={remove}
            />
          ))
        : null}
      {actionKind === "steps" ? (
        <Button
          size="sm"
          onPress={() =>
            // Une étape agent reste la dernière : la nouvelle étape vient avant elle.
            setSteps((current) =>
              current.at(-1)?.kind === "agent"
                ? [...current.slice(0, -1), newStep(), ...current.slice(-1)]
                : [...current, newStep()],
            )
          }
        >
          {t.addStep}
        </Button>
      ) : null}
      {actionKind === "script" ? (
        <>
          <Select
            label={t.script}
            isRequired
            options={sections}
            value={script}
            onChange={(id) => {
              setScript(id);
              setScriptFile(null);
            }}
            description={t.scriptSelectDescription}
          />
          <Button size="sm" isPending={creating === "python"} onPress={() => void createScript("python")}>
            {t.newPythonScript}
          </Button>
          <Button size="sm" isPending={creating === "ts"} onPress={() => void createScript("ts")}>
            {t.newTypeScriptScript}
          </Button>
          {scriptFile ? (
            <Button
              size="sm"
              variant="subtle"
              onPress={() =>
                void invoke("files.open", { path: scriptFile }).catch((failure) =>
                  notify({ title: t.scriptNotOpened, description: errorMessage(failure), tone: "error" }),
                )
              }
            >
              {t.openScript}
            </Button>
          ) : null}
        </>
      ) : null}
      {actionKind === "agent" ? (
        <>
          <RadioButtonGroup
            label={t.agentOf}
            isRequired
            value={agentOf}
            onChange={(value) => {
              setAgentOf(value === "page" ? "page" : "space");
              setConversation(null);
            }}
          >
            <RadioButtonGroup.Option value="space" description={t.spaceAgentDescription}>
              {t.spaceAgentOption}
            </RadioButtonGroup.Option>
            <RadioButtonGroup.Option value="page" description={t.pageAgentDescription}>
              {t.pageAgentOption}
            </RadioButtonGroup.Option>
          </RadioButtonGroup>
          {agentOf === "page" ? (
            <Select
              label={t.page}
              isRequired
              placeholder={conversations ? t.choose : t.loading}
              options={agentPages}
              value={pageRef}
              onChange={(id) => {
                setPageRef(id);
                setDocumentId(NONE);
                setConversation(null);
              }}
              description={conversations && agentPages.length === 0 ? t.noAgentPage : t.pageSelectDescription}
            />
          ) : null}
          <TextArea
            label={t.instruction}
            isRequired
            value={instruction}
            onChange={setInstruction}
            minRows={4}
            placeholder={t.instructionPlaceholder}
            description={t.instructionDescription}
          />
          <NumberField
            label={t.maxDuration}
            unit={t.minutesUnit}
            isRequired
            minValue={1}
            maxValue={maxMinutes}
            value={minutes}
            onChange={setMinutes}
            description={target === "existing" ? t.maxDurationExisting : t.maxDurationNew}
          />
          <RadioButtonGroup
            label={t.conversation}
            isRequired
            value={target}
            onChange={(value) => setTarget(value === "existing" ? "existing" : "new")}
          >
            <RadioButtonGroup.Option
              value="new"
              description={agentOf === "page" ? t.newPageConversationDescription : t.newConversationDescription}
            >
              {t.newConversationOption}
            </RadioButtonGroup.Option>
            <RadioButtonGroup.Option value="existing" description={t.existingConversationDescription}>
              {t.existingConversationOption}
            </RadioButtonGroup.Option>
          </RadioButtonGroup>
          {agentOf === "page" && target === "new" && pageRef ? (
            <Select
              label={t.document}
              options={[{ id: NONE, label: t.noDocument }, ...pageDocuments]}
              value={chosenDocument ? documentId : NONE}
              onChange={(id) => setDocumentId(id ?? NONE)}
              description={t.documentDescription}
            />
          ) : null}
          {target === "existing" && (agentOf === "space" || pageRef) ? (
            <Select
              label={t.targetConversation}
              isRequired
              placeholder={conversations ? t.choose : t.loading}
              options={(conversations ?? [])
                .filter((choice) => !choice.archived || choice.id === conversation)
                .filter(
                  (choice) =>
                    agentOf === "space" || (choice.origin?.agent === true && choice.origin.reference === pageRef),
                )
                .map((choice) => {
                  // Une page garde ses règles ; ailleurs, seul « Accord à chaque action » ne peut pas avancer seul.
                  const page = agentOf === "page";
                  const refused = page ? choice.autonomy !== "workspace" : choice.autonomy === "strict";
                  const label = page ? t.notOnlyFolder : t.asksEachAction;
                  return {
                    id: choice.id,
                    label: refused ? label(choice.title) : choice.title,
                    isDisabled: refused && choice.id !== conversation,
                  };
                })}
              value={conversation}
              onChange={setConversation}
              description={agentOf === "page" ? t.targetPageDescription : t.targetDescription}
            />
          ) : null}
        </>
      ) : null}
      <RadioButtonGroup
        label={t.trigger}
        isRequired
        value={kind}
        onChange={(value) => setKind((value ?? "cron") as AutomationTrigger["kind"])}
      >
        <RadioButtonGroup.Option value="cron" description={t.cronDescription}>
          {t.cronOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="webhook" description={t.webhookDescription}>
          {t.webhookOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="script" description={t.scriptTriggerDescription}>
          {t.scriptTriggerOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="state" description={t.stateDescription}>
          {t.stateOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="continuous" description={t.continuousDescription}>
          {t.continuousOption}
        </RadioButtonGroup.Option>
      </RadioButtonGroup>
      {kind === "state" ? (
        <>
          <Select
            label={t.state}
            isRequired
            options={(declaredStates ?? []).map((declared) => ({
              id: declared.name,
              label: declared.description ? `${declared.name} — ${declared.description}` : declared.name,
            }))}
            value={watched}
            onChange={(id) => {
              setWatched(id);
              setWatchedParams({});
            }}
            description={declaredStates && declaredStates.length === 0 ? t.noState : undefined}
          />
          {(watchedState?.params ?? []).map((param) => (
            <TextInput
              key={param}
              label={t.parameter(param)}
              value={watchedParams[param] ?? ""}
              onChange={(value) => setWatchedParams((current) => ({ ...current, [param]: value }))}
              description={t.parameterDescription}
            />
          ))}
        </>
      ) : null}
      {kind === "cron" ? (
        <TextInput
          label={t.cron}
          isRequired
          value={cron}
          onChange={setCron}
          placeholder="0 8 * * 1-5"
          description={t.cronHelp}
        />
      ) : null}
      <Fieldset legend={t.supervisionLegend}>
        <Select
          label={t.owner}
          isRequired
          options={owners}
          value={owner}
          onChange={(id) => setOwner(id ?? ALFRED_AGENT)}
          description={roster ? t.ownerDescription : t.agentsLoading}
        />
        <Checkbox
          isSelected={Boolean(supervision.exceptions)}
          onChange={(value) => superviseWith({ exceptions: value })}
          description={t.exceptionsDescription}
        >
          {t.exceptions(ownerName)}
        </Checkbox>
        {supervision.exceptions ? (
          <TextInput
            label={t.exceptionIf}
            value={supervision.exceptionIf ?? ""}
            onChange={(value) => superviseWith({ exceptionIf: value })}
            placeholder={t.exceptionIfPlaceholder}
            description={t.exceptionIfDescription}
          />
        ) : null}
        <Select
          label={t.review}
          options={REVIEWS.map((id) => ({ id, label: t.reviewOptions[id] }))}
          value={supervision.review ?? "never"}
          onChange={(id) => superviseWith({ review: (id ?? "never") as AutomationReview })}
          description={t.reviewDescription}
        />
        <Checkbox
          isSelected={Boolean(supervision.notify)}
          onChange={(value) => superviseWith({ notify: value })}
          description={t.notifyWhenActingDescription}
        >
          {t.notifyWhenActing}
        </Checkbox>
      </Fieldset>
      <Checkbox isSelected={enabled} onChange={setEnabled} description={t.enabledDescription}>
        {t.enabledOnSave}
      </Checkbox>
    </Modal>
  );
}
