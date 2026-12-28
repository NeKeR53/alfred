/**
 * Formulaire d’une automatisation de l’espace (voir docs/automatisations.md) : un déclencheur (planning cron, appel
 * HTTP local, script, un état qui change) lance une action (des fonctions dans l’ordre, ou un script). Un agent ne part
 * que si le script le demande (A-36). Il s’ouvre en modale depuis la page Activité.
 */
import { useEffect, useState } from "react";
import {
  Alert,
  Button,
  Checkbox,
  DatePicker,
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
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { setComposerDraft } from "../agent/drafts";
import { ensureThread, openThread } from "../agent/threadActions";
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
  type CalendarTrigger,
  type DeclaredState,
  listDeclaredStates,
  MAX_ASK_MINUTES,
  newAutomationScript,
  STEP_CAPABILITIES,
  saveAutomation,
} from "./api";

const NONE = "__aucun__";

/** Ce que lance une étape : une fonction, une capacité d’Alfred (A-22) ou une question à l’utilisateur (A-30). */
type StepKind = "function" | "capability" | "ask";

const REVIEWS: readonly AutomationReview[] = ["never", "daily", "weekly"];

/** Une étape telle que le formulaire la tient : l’entrée en texte JSON. */
interface StepDraft {
  key: string;
  kind: StepKind;
  function: string | null;
  capability: string | null;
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
  return {
    ...newStep(),
    kind: step.capability ? "capability" : step.ask ? "ask" : "function",
    function: step.function ?? null,
    capability: step.capability ?? null,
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
  if (!step.function) return undefined;
  return {
    function: step.function,
    input,
    ...(step.instance !== NONE ? { instance: step.instance } : {}),
    ...when,
    ...after,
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
  removable,
  inputError,
  functions,
  sections,
  update,
  remove,
}: {
  step: StepDraft;
  index: number;
  removable: boolean;
  inputError: string | undefined;
  functions: AutomationFunction[];
  sections: ReturnType<typeof functionSections>;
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
          ]}
          value={step.kind}
          onChange={(id) => update(step.key, { kind: (id ?? "function") as StepKind })}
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
            // A-36 : une automatisation ne commence pas par un appel au modèle.
            options={STEP_CAPABILITIES.map((id) => ({
              id,
              label: t.capabilities[id].label,
              isDisabled: index === 0 && id !== "shell.notify" && id !== step.capability,
            }))}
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
        {step.kind !== "ask" ? (
          <TextArea
            label={t.input}
            value={step.input}
            onChange={(value) => update(step.key, { input: value })}
            minRows={2}
            error={inputError}
            description={index === 0 ? t.inputFirstDescription : t.inputNextDescription}
          />
        ) : null}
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
        {step.kind !== "ask" ? (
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

/** « 2027-01-05T09:50 », l’heure locale d’un instant : la valeur du champ date et heure. */
function localMinute(iso: string): string {
  const date = new Date(iso);
  const two = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}T${two(date.getHours())}:${two(date.getMinutes())}`;
}

/** Selon l’agenda (A-38) : la source, avant ou après, et les filtres. */
function CalendarFields({
  calendar,
  watch,
  offset,
  setOffset,
  side,
  setSide,
  functions,
}: {
  calendar: CalendarTrigger;
  watch: (patch: Partial<CalendarTrigger>) => void;
  offset: number | null;
  setOffset: (value: number | null) => void;
  side: "before" | "after";
  setSide: (value: "before" | "after") => void;
  functions: AutomationFunction[];
}) {
  const t = useT().automations.timed;
  // La source est un script gardé d’un agent : ses références seulement, plus celle déjà enregistrée.
  const scripts = functionSections(functions.filter((fn) => fn.module.startsWith("agent:")));
  if (calendar.source && !functions.some((fn) => fn.reference === calendar.source))
    scripts.push({ title: t.source, options: [{ id: calendar.source, label: calendar.source }] });
  return (
    <>
      <Select
        label={t.source}
        isRequired
        options={scripts}
        value={calendar.source || null}
        onChange={(id) => watch({ source: id ?? "" })}
        description={scripts.length === 0 ? t.noSource : t.sourceDescription}
      />
      <Select
        label={t.on}
        isRequired
        options={[
          { id: "time", label: t.onTime },
          { id: "change", label: t.onChange },
        ]}
        value={calendar.on ?? "time"}
        onChange={(id) => watch({ on: id === "change" ? "change" : "time" })}
      />
      {calendar.on === "change" ? null : (
        <>
          <NumberField label={t.minutes} isRequired minValue={0} maxValue={43200} value={offset} onChange={setOffset} />
          <Select
            label={t.side}
            isRequired
            options={[
              { id: "before", label: t.before },
              { id: "after", label: t.after },
            ]}
            value={side}
            onChange={(id) => setSide(id === "after" ? "after" : "before")}
          />
          <Select
            label={t.anchor}
            isRequired
            options={[
              { id: "start", label: t.start },
              { id: "end", label: t.end },
            ]}
            value={calendar.anchor ?? "start"}
            onChange={(id) => watch({ anchor: id === "end" ? "end" : "start" })}
          />
        </>
      )}
      <TextInput label={t.title} value={calendar.title ?? ""} onChange={(title) => watch({ title })} />
      <Checkbox isSelected={calendar.withGuests === true} onChange={(withGuests) => watch({ withGuests })}>
        {t.withGuests}
      </Checkbox>
      <Checkbox isSelected={calendar.allDay === true} onChange={(allDay) => watch({ allDay })}>
        {t.allDay}
      </Checkbox>
    </>
  );
}

export function AutomationForm(props: {
  initial?: AutomationItem;
  preset?: { name: string; steps: AutomationStep[] };
  functions: AutomationFunction[];
  onClose: () => void;
}) {
  // Une automatisation d’avant A-36 lance un agent directement : elle se lit, et Alfred la convertit.
  return props.initial?.stopped ? (
    <StoppedAutomation item={props.initial} onClose={props.onClose} />
  ) : (
    <EditForm {...props} />
  );
}

/** Les consignes d’une ancienne forme : son action « agent », ou son étape agent. */
function instructionsOf(action: AutomationAction): string[] {
  if (action.kind === "agent") return [action.instruction];
  if (action.kind === "steps") return action.steps.flatMap((step) => (step.agent ? [step.agent.instruction] : []));
  return [];
}

function StoppedAutomation({ item, onClose }: { item: AutomationItem; onClose: () => void }) {
  const t = useT().automations;
  // Le message attend dans la saisie d’Alfred : rien ne part sans l’utilisateur.
  const ask = async () => {
    try {
      const thread = await ensureThread();
      setComposerDraft(thread, { text: t.convertDraft(item.name, item.id) });
      await openThread();
      onClose();
    } catch (failure) {
      notify({ title: t.alfredNotOpened, description: errorMessage(failure), tone: "error" });
    }
  };
  return (
    <Modal
      isOpen
      size="lg"
      title={item.name}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose}>{t.cancel}</Button>
          <Button variant="primary" onPress={() => void ask()}>
            {t.askAlfred}
          </Button>
        </>
      }
    >
      <Alert tone="warning">{item.problem}</Alert>
      {instructionsOf(item.action).map((instruction) => (
        <TextArea key={instruction} label={t.instruction} isReadOnly isRequired minRows={4} value={instruction} />
      ))}
    </Modal>
  );
}

function EditForm({
  initial,
  preset,
  functions,
  onClose,
}: {
  initial?: AutomationItem;
  preset?: { name: string; steps: AutomationStep[] };
  functions: AutomationFunction[];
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
  // Le responsable (A-27). Tant que la liste des agents n’a pas répondu, le choix le dit.
  useRetain(rosterStore);
  const roster = rosterStore.useStore((state) => state.data);
  // Sans choix (`null`), le responsable est celui du cœur : l’auteur du script gardé, sinon Alfred.
  const [chosenOwner, setOwner] = useState<string | null>(initial?.ownerSet ?? null);
  const owner = chosenOwner ?? initial?.owner ?? ALFRED_AGENT;
  const [supervision, setSupervision] = useState<AutomationSupervision>(initial?.supervision ?? {});
  const superviseWith = (patch: Partial<AutomationSupervision>) =>
    setSupervision((current) => ({ ...current, ...patch }));
  /** Agents à fiche validés : ils peuvent répondre d’une automatisation. */
  const fiches = knownAgents(roster)
    .filter((agent) => !agent.builtIn && !agent.error)
    .map((agent) => ({ id: agent.id, label: agent.name }));
  /** Responsables possibles : Alfred et les agents à fiche ; un responsable enregistré qui n’y est plus reste visible. */
  const owners = [{ id: ALFRED_AGENT, label: "Alfred" }, ...fiches];
  if (!owners.some((option) => option.id === owner)) owners.push({ id: owner, label: owner });
  const ownerName = owners.find((option) => option.id === owner)?.label ?? owner;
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
  // Une seule fois (A-37) et selon l’agenda (A-38).
  const [onceAt, setOnceAt] = useState<string | null>(
    initial?.trigger.kind === "once" ? localMinute(initial.trigger.at) : null,
  );
  const [calendar, setCalendar] = useState<CalendarTrigger>(
    initial?.trigger.kind === "calendar" ? initial.trigger : { kind: "calendar", source: "", minutes: -10 },
  );
  const [offset, setOffset] = useState<number | null>(Math.abs(calendar.minutes ?? 0));
  const [side, setSide] = useState<"before" | "after">((calendar.minutes ?? -1) > 0 ? "after" : "before");
  const watch = (patch: Partial<CalendarTrigger>) => setCalendar((current) => ({ ...current, ...patch }));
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
    return script ? { kind: "script", function: script } : undefined;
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

  const timed = ((): AutomationTrigger | undefined => {
    if (kind === "once") {
      if (!onceAt) return undefined;
      // Heure inchangée : l’instant rangé reste, avec son décalage.
      const kept = initial?.trigger.kind === "once" && localMinute(initial.trigger.at) === onceAt;
      return {
        ...(initial?.trigger.kind === "once" ? initial.trigger : {}),
        kind,
        at: kept && initial?.trigger.kind === "once" ? initial.trigger.at : onceAt,
      };
    }
    if (!calendar.source || (calendar.on !== "change" && offset === null)) return undefined;
    const { title, ...rest } = calendar;
    return {
      ...rest,
      minutes: side === "before" ? -(offset ?? 0) : (offset ?? 0),
      ...(title?.trim() ? { title: title.trim() } : {}),
    };
  })();
  const incomplete =
    (kind === "cron" && !cron.trim()) ||
    (kind === "state" && !watched) ||
    ((kind === "once" || kind === "calendar") && !timed);

  const submit = async () => {
    if (!name.trim() || !built || incomplete) return;
    const params = Object.fromEntries(
      (watchedState?.params ?? [])
        .map((param) => [param, (watchedParams[param] ?? "").trim()] as const)
        .filter(([, value]) => value !== ""),
    );
    const trigger: AutomationTrigger =
      kind === "once" || kind === "calendar"
        ? (timed as AutomationTrigger)
        : kind === "cron"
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
            isDisabled={!name.trim() || !built || incomplete}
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
      </RadioButtonGroup>
      {actionKind === "steps"
        ? steps.map((step, index) => (
            <StepFields
              key={step.key}
              step={step}
              index={index}
              removable={steps.length > 1}
              inputError={parsedSteps[index]?.error}
              functions={functions}
              sections={sections}
              update={update}
              remove={remove}
            />
          ))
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
        <RadioButtonGroup.Option value="once" description={t.timed.onceDescription}>
          {t.timed.onceOption}
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option value="calendar" description={t.timed.calendarDescription}>
          {t.timed.calendarOption}
        </RadioButtonGroup.Option>
      </RadioButtonGroup>
      {kind === "once" ? (
        <DatePicker label={t.timed.onceAt} isRequired granularity="minute" value={onceAt} onChange={setOnceAt} />
      ) : null}
      {kind === "calendar" ? (
        <CalendarFields
          calendar={calendar}
          watch={watch}
          offset={offset}
          setOffset={setOffset}
          side={side}
          setSide={setSide}
          functions={functions}
        />
      ) : null}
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
