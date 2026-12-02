/**
 * Formulaire d’une automatisation de l’espace (voir docs/automatisations.md) : un déclencheur (planning cron, appel
 * HTTP local, script, un état qui change) lance une action (des fonctions dans l’ordre, un script, ou une
 * conversation avec l’agent). Il s’ouvre en modale depuis la page Activité.
 */
import { useEffect, useMemo, useState } from "react";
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
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { errorMessage } from "../vault/api";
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
export function parseInput(text: string): { value?: Record<string, unknown>; error?: string } {
  try {
    const value: unknown = JSON.parse(text.trim() || "{}");
    if (value === null || typeof value !== "object" || Array.isArray(value))
      return { error: 'L’entrée doit être un objet JSON, par exemple {} ou { "projet": "ACME" }.' };
    if ("event" in value) return { error: "La clé « event » est réservée : elle reçoit ce qu’apporte le déclencheur." };
    return { value: value as Record<string, unknown> };
  } catch {
    return { error: "JSON illisible : vérifiez les guillemets et les virgules." };
  }
}

/**
 * Formulaire de création ou de modification, en modale. `preset` préremplit une création (nom et étapes). Après
 * l’enregistrement, le cœur émet `automations:changed` : le store relit, le formulaire ne relit rien.
 */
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
  const [conversations, setConversations] = useState<ConversationChoice[]>();
  useEffect(() => {
    if (actionKind !== "agent" || target !== "existing" || conversations) return;
    listConversations().then(setConversations, () => setConversations([]));
  }, [actionKind, target, conversations]);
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

  const sections = useMemo(() => {
    const byModule = new Map<string, { title: string; options: Array<{ id: string; label: string }> }>();
    for (const fn of functions) {
      const section = byModule.get(fn.module) ?? { title: fn.moduleName, options: [] };
      section.options.push({ id: fn.reference, label: fn.description ? `${fn.id} — ${fn.description}` : fn.id });
      byModule.set(fn.module, section);
    }
    return [...byModule.values()];
  }, [functions]);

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
    return {
      kind: "agent",
      instruction: instruction.trim(),
      maxMinutes: minutes,
      ...(target === "existing" && conversation ? { conversation } : {}),
    };
  })();

  const createScript = async (runtime: "python" | "ts") => {
    setCreating(runtime);
    setError(undefined);
    try {
      const made = await newAutomationScript(name.trim() || "script", runtime);
      setScript(made.reference);
      setScriptFile(made.file);
      notify({ title: "Script créé", description: made.file, tone: "success" });
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setCreating(undefined);
    }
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
    try {
      await saveAutomation(draft);
      notify({ title: initial ? "Automatisation modifiée" : "Automatisation créée", tone: "success" });
      onClose();
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      isOpen
      size="lg"
      title={initial ? `Modifier « ${initial.name} »` : "Nouvelle automatisation"}
      description="Une action lancée sans vous, tant qu’Alfred est ouvert."
      isBusy={busy}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button isDisabled={busy} onPress={onClose}>
            Annuler
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            isDisabled={!name.trim() || !built || (kind === "cron" && !cron.trim()) || (kind === "state" && !watched)}
            onPress={() => void submit()}
          >
            Enregistrer
          </Button>
        </>
      }
    >
      {error ? (
        <Alert tone="danger" announce>
          {error}
        </Alert>
      ) : null}
      <TextInput label="Nom" isRequired autoFocus value={name} onChange={setName} placeholder="Relance des impayés" />
      <RadioButtonGroup
        label="Action"
        isRequired
        value={actionKind}
        onChange={(value) => setActionKind((value ?? "steps") as AutomationAction["kind"])}
      >
        <RadioButtonGroup.Option
          value="steps"
          description="Une ou plusieurs fonctions ; la sortie d’une étape peut nourrir la suivante, avec des conditions simples."
        >
          Fonctions, dans l’ordre
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option
          value="script"
          description="Une fonction qui enchaîne les autres avec sa propre logique (Python ou TypeScript). Son code fait partie de votre accord."
        >
          Script
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option
          value="agent"
          description="Une conversation avec l’agent, sans surveillance : il appelle les fonctions de l’espace, rien d’autre."
        >
          Agent
        </RadioButtonGroup.Option>
      </RadioButtonGroup>
      {actionKind === "steps"
        ? steps.map((step, index) => {
            const accounts = functions.find((fn) => fn.reference === step.function)?.instances ?? [];
            const n = index + 1;
            return [
              <Fieldset key={step.key} legend={`Étape ${n}`}>
                <Select
                  label="Fonction"
                  isRequired
                  options={sections}
                  value={step.function}
                  onChange={(id) => update(step.key, { function: id, instance: NONE })}
                  description={
                    functions.length === 0 ? "Aucune fonction dans l’espace : demandez-en une à l’agent." : undefined
                  }
                />
                {accounts.length > 0 ? (
                  <Select
                    label="Compte"
                    description="Passé à la fonction dans input.instance."
                    options={[
                      { id: NONE, label: "Aucun (compte par défaut)" },
                      ...accounts.map((account) => ({ id: account.id, label: account.label })),
                    ]}
                    value={step.instance}
                    onChange={(id) => update(step.key, { instance: id ?? NONE })}
                  />
                ) : null}
                <TextArea
                  label="Entrée (JSON)"
                  value={step.input}
                  onChange={(value) => update(step.key, { input: value })}
                  minRows={2}
                  error={parsedSteps[index]?.error}
                  description={
                    index === 0
                      ? 'Objet passé à la fonction. Une valeur "$event.body.id" est remplacée par la donnée du déclencheur.'
                      : 'Une valeur "$prev.total" (étape précédente), "$steps.1.items" ou "$event.body.id" est remplacée par la valeur lue.'
                  }
                />
                <TextInput
                  label="Lancer seulement si"
                  value={step.when}
                  onChange={(value) => update(step.key, { when: value })}
                  placeholder={index === 0 ? "$event.body.type == paiement" : "$prev.total > 0"}
                  description="Une comparaison : == != > >= < <= contient existe vide non-vide. Vide : toujours."
                />
                <TextInput
                  label="Arrêter ensuite si"
                  value={step.stopIf}
                  onChange={(value) => update(step.key, { stopIf: value })}
                  placeholder="$prev.restant == 0"
                />
                <Checkbox
                  isSelected={step.continueOnError}
                  onChange={(value) => update(step.key, { continueOnError: value })}
                >
                  Continuer si elle échoue
                </Checkbox>
              </Fieldset>,
              steps.length > 1 ? (
                <Button
                  key={`${step.key}-retirer`}
                  size="sm"
                  variant="subtle"
                  onPress={() => setSteps((current) => current.filter((other) => other.key !== step.key))}
                >
                  {`Retirer l’étape ${n}`}
                </Button>
              ) : null,
            ];
          })
        : null}
      {actionKind === "steps" ? (
        <Button size="sm" onPress={() => setSteps((current) => [...current, newStep()])}>
          Ajouter une étape
        </Button>
      ) : null}
      {actionKind === "script" ? (
        <>
          <Select
            label="Script"
            isRequired
            options={sections}
            value={script}
            onChange={(id) => {
              setScript(id);
              setScriptFile(null);
            }}
            description="Une fonction de l’espace. Elle reçoit input.event et appelle les autres par functions.call."
          />
          <Button size="sm" isPending={creating === "python"} onPress={() => void createScript("python")}>
            Nouveau script Python
          </Button>
          <Button size="sm" isPending={creating === "ts"} onPress={() => void createScript("ts")}>
            Nouveau script TypeScript
          </Button>
          {scriptFile ? (
            <Button
              size="sm"
              variant="subtle"
              onPress={() =>
                void invoke("files.open", { path: scriptFile }).catch((failure) =>
                  notify({ title: "Le script ne s’est pas ouvert", description: errorMessage(failure), tone: "error" }),
                )
              }
            >
              Ouvrir le script
            </Button>
          ) : null}
        </>
      ) : null}
      {actionKind === "agent" ? (
        <>
          <TextArea
            label="Consigne"
            isRequired
            value={instruction}
            onChange={setInstruction}
            minRows={4}
            placeholder="Relis les factures impayées de plus de 30 jours et relance chaque client par sa fonction d’envoi."
            description="L’agent reçoit aussi les données du déclencheur. Personne ne regarde : il appelle les fonctions de l’espace et écrit dans son dossier, rien d’autre, et ne pose pas de question."
          />
          <NumberField
            label="Durée maximale"
            unit="minutes"
            isRequired
            minValue={1}
            maxValue={maxMinutes}
            value={minutes}
            onChange={setMinutes}
            description={
              target === "existing"
                ? "Attente de son tour comprise. Au-delà, le message sort de la file ou le tour est arrêté, et le passage compte comme un échec."
                : "Au-delà, la conversation est arrêtée et le passage compte comme un échec."
            }
          />
          <RadioButtonGroup
            label="Conversation"
            isRequired
            value={target}
            onChange={(value) => setTarget(value === "existing" ? "existing" : "new")}
          >
            <RadioButtonGroup.Option
              value="new"
              description="Chaque passage ouvre sa conversation, dans le dossier de l’automatisation."
            >
              Une nouvelle conversation à chaque passage
            </RadioButtonGroup.Option>
            <RadioButtonGroup.Option
              value="existing"
              description="Chaque passage y ajoute la consigne, marquée « Depuis l’automatisation ». Si l’agent y travaille, le message attend son tour."
            >
              Une conversation existante
            </RadioButtonGroup.Option>
          </RadioButtonGroup>
          {target === "existing" ? (
            <Select
              label="Conversation visée"
              isRequired
              placeholder={conversations ? "Choisir…" : "Chargement…"}
              options={(conversations ?? [])
                .filter((choice) => !choice.archived || choice.id === conversation)
                .map((choice) => ({
                  id: choice.id,
                  label:
                    choice.autonomy === "workspace"
                      ? choice.title
                      : `${choice.title} (mode : pas seulement son dossier)`,
                  isDisabled: choice.autonomy !== "workspace" && choice.id !== conversation,
                }))}
              value={conversation}
              onChange={setConversation}
              description="Seulement une conversation en mode « Seulement dans son dossier ». Changer de conversation remet l’automatisation à valider."
            />
          ) : null}
        </>
      ) : null}
      <RadioButtonGroup
        label="Déclencheur"
        isRequired
        value={kind}
        onChange={(value) => setKind((value ?? "cron") as AutomationTrigger["kind"])}
      >
        <RadioButtonGroup.Option value="cron" description="À heures fixes, en heure locale.">
          Planning
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option
          value="webhook"
          description="Un service (webhook) ou un autre programme appelle son adresse locale, avec son secret."
        >
          Appel HTTP local
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option
          value="script"
          description="Une page, une fonction ou un script de l’espace la lance par automations.trigger."
        >
          Script
        </RadioButtonGroup.Option>
        <RadioButtonGroup.Option
          value="state"
          description="Quand une donnée d’un service change (un nouveau ticket, un CI qui passe au rouge). Active, elle garde cette donnée à jour, même sans page ouverte."
        >
          Un état change
        </RadioButtonGroup.Option>
      </RadioButtonGroup>
      {kind === "state" ? (
        <>
          <Select
            label="État"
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
            description={
              declaredStates && declaredStates.length === 0
                ? "Aucun module ne déclare d’état : un module de service en déclare (demandez-le à l’agent)."
                : undefined
            }
          />
          {(watchedState?.params ?? []).map((param) => (
            <TextInput
              key={param}
              label={`Paramètre ${param}`}
              value={watchedParams[param] ?? ""}
              onChange={(value) => setWatchedParams((current) => ({ ...current, [param]: value }))}
              description="Vide : l’état sans ce paramètre."
            />
          ))}
        </>
      ) : null}
      {kind === "cron" ? (
        <TextInput
          label="Planning (cron)"
          isRequired
          value={cron}
          onChange={setCron}
          placeholder="0 8 * * 1-5"
          description="Minute, heure, jour, mois, jour de la semaine. 0 8 * * 1-5 : à 8 h du lundi au vendredi. */15 * * * * : tous les quarts d’heure."
        />
      ) : null}
      <Checkbox
        isSelected={enabled}
        onChange={setEnabled}
        description="Sinon, elle attend en pause : vous l’activez depuis sa ligne."
      >
        Active dès l’enregistrement
      </Checkbox>
    </Modal>
  );
}
