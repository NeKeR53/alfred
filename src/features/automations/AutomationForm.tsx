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
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import {
  type AutomationAction,
  type AutomationDraft,
  type AutomationFunction,
  type AutomationItem,
  type AutomationStep,
  type AutomationTrigger,
  type ConversationChoice,
  type DeclaredState,
  listConversations,
  listDeclaredStates,
  newAutomationScript,
  saveAutomation,
} from "./api";

const NONE = "__aucun__";

/** Une étape telle que le formulaire la tient : l’entrée en texte JSON. */
interface StepDraft {
  key: string;
  function: string | null;
  instance: string;
  input: string;
  when: string;
  stopIf: string;
  continueOnError: boolean;
}

const newStep = (): StepDraft => ({
  key: crypto.randomUUID(),
  function: null,
  instance: NONE,
  input: "{}",
  when: "",
  stopIf: "",
  continueOnError: false,
});

function stepDraft(step: AutomationStep): StepDraft {
  return {
    key: crypto.randomUUID(),
    function: step.function,
    instance: step.instance ?? NONE,
    input: JSON.stringify(step.input ?? {}, null, 2),
    when: step.when ?? "",
    stopIf: step.stopIf ?? "",
    continueOnError: step.onError === "continue",
  };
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
  const [conversations, setConversations] = useState<ConversationChoice[]>();
  useEffect(() => {
    if (actionKind !== "agent" || (target !== "existing" && agentOf !== "page") || conversations) return;
    listConversations().then(setConversations, () => setConversations([]));
  }, [actionKind, target, agentOf, conversations]);
  const snapshot = useShell((state) => state.snapshot);
  // Pages avec un agent : celles qui le déclarent dans module.json, et celles qui ont déjà placé une conversation.
  const agentPages = agentPagesOf(snapshot, conversations, pageRef);
  // Documents de la page qui ont une conversation, le plus récent d’abord (la liste vient triée du cœur).
  const pageDocuments = pageDocumentsOf(conversations, pageRef, action, documentId);
  const chosenDocument = pageDocuments.find((document) => document.id === documentId);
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
  const [enabled, setEnabled] = useState(initial ? initial.enabled || initial.status === "toValidate" : true);
  const [busy, setBusy] = useState(false);
  const [creating, setCreating] = useState<"python" | "ts">();
  const [error, setError] = useState<string>();

  const sections = functionSections(functions);

  const update = (key: string, patch: Partial<StepDraft>) =>
    setSteps((current) => current.map((step) => (step.key === key ? { ...step, ...patch } : step)));
  const parsedSteps = steps.map((step) => parseInput(step.input));

  const built = ((): AutomationAction | undefined => {
    if (actionKind === "steps") {
      if (steps.some((step) => !step.function) || parsedSteps.some((parsed) => parsed.error)) return undefined;
      return {
        kind: "steps",
        steps: steps.map((step, index) => ({
          function: step.function ?? "",
          input: parsedSteps[index]?.value ?? {},
          ...(step.instance !== NONE ? { instance: step.instance } : {}),
          ...(step.when.trim() ? { when: step.when.trim() } : {}),
          ...(step.stopIf.trim() ? { stopIf: step.stopIf.trim() } : {}),
          ...(step.continueOnError ? { onError: "continue" as const } : {}),
        })),
      };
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
    const draft: AutomationDraft = {
      ...(initial ? { id: initial.id } : {}),
      name: name.trim(),
      action: built,
      trigger,
      enabled,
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
        ? steps.map((step, index) => {
            const accounts = functions.find((fn) => fn.reference === step.function)?.instances ?? [];
            const n = index + 1;
            return [
              <Fieldset key={step.key} legend={t.step(n)}>
                <Select
                  label={t.function}
                  isRequired
                  options={sections}
                  value={step.function}
                  onChange={(id) => update(step.key, { function: id, instance: NONE })}
                  description={functions.length === 0 ? t.noFunction : undefined}
                />
                {accounts.length > 0 ? (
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
                <TextArea
                  label={t.input}
                  value={step.input}
                  onChange={(value) => update(step.key, { input: value })}
                  minRows={2}
                  error={parsedSteps[index]?.error}
                  description={index === 0 ? t.inputFirstDescription : t.inputNextDescription}
                />
                <TextInput
                  label={t.when}
                  value={step.when}
                  onChange={(value) => update(step.key, { when: value })}
                  placeholder={index === 0 ? t.whenFirstPlaceholder : t.whenNextPlaceholder}
                  description={t.whenDescription}
                />
                <TextInput
                  label={t.stopIf}
                  value={step.stopIf}
                  onChange={(value) => update(step.key, { stopIf: value })}
                  placeholder={t.stopIfPlaceholder}
                />
                <Checkbox
                  isSelected={step.continueOnError}
                  onChange={(value) => update(step.key, { continueOnError: value })}
                >
                  {t.continueOnError}
                </Checkbox>
              </Fieldset>,
              steps.length > 1 ? (
                <Button
                  key={`${step.key}-retirer`}
                  size="sm"
                  variant="subtle"
                  onPress={() => setSteps((current) => current.filter((other) => other.key !== step.key))}
                >
                  {t.removeStep(n)}
                </Button>
              ) : null,
            ];
          })
        : null}
      {actionKind === "steps" ? (
        <Button size="sm" onPress={() => setSteps((current) => [...current, newStep()])}>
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
                .map((choice) => ({
                  id: choice.id,
                  label: choice.autonomy === "workspace" ? choice.title : t.notOnlyFolder(choice.title),
                  isDisabled: choice.autonomy !== "workspace" && choice.id !== conversation,
                }))}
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
      <Checkbox isSelected={enabled} onChange={setEnabled} description={t.enabledDescription}>
        {t.enabledOnSave}
      </Checkbox>
    </Modal>
  );
}
