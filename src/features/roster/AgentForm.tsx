/**
 * Fiche d’un agent (AP-6), en modale depuis Réglages › Agents : nom, mission en une phrase, consignes, skills
 * autorisés parmi ceux de l’espace et du poste, sans import (AP-40 ; seuls permis : le harnais refuse les autres, `agent_skill_fence.rs`), capacités
 * d’Alfred permises (AP-14 : le cœur refuse les autres, `agent_capabilities.rs`), harnais et modèle, ce qu’il fait sans
 * demander, les dossiers du poste qu’il lit (AP-16, `AgentFolders.tsx`) et les automatisations qui le lancent. Enregistrer vaut accord de l’utilisateur (`roster.save`).
 *
 * Chemin de chargement : la fiche s’affiche tout de suite avec les champs à saisir et les capacités (connues
 * d’avance : le catalogue) ; les skills et les automatisations se lisent en parallèle et remplissent leurs listes à
 * leur arrivée. Une liste qui ne répond pas laisse le reste de
 * la fiche utilisable ; une liste en panne se dit sous son libellé, jamais comme une liste vide.
 */
import { useEffect, useState } from "react";
import { Alert, Button, Checkbox, CheckboxGroup, ComboBox, Modal, Select, TextArea, TextInput } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { ALL_PROVIDERS, PROVIDER_LABEL, type Provider } from "../agent/harness";
import type { AutomationsList } from "../automations/api";
import type { Skill, SkillsList } from "../skills/store";
import { AgentFolders, useAgentFolders } from "./AgentFolders";
import { AGENT_CAPABILITIES, DEFAULT_CAPABILITIES } from "./capabilities";
import type { FreeAction, RosterAgent } from "./store";

const DEFAULT = "default";

type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "error"; error: string };

interface Choice {
  id: string;
  label: string;
  /** Skill : d’où il vient (son dossier sur le poste), et son groupe dans la liste. */
  description?: string;
  section?: string;
}

/** Une liste lue à l’ouverture de la fiche ; la fermeture l’oublie. */
function useChoices(read: () => Promise<Choice[]>): Loadable<Choice[]> {
  const [state, setState] = useState<Loadable<Choice[]>>({ status: "loading" });
  useEffect(() => {
    let alive = true;
    read().then(
      (value) => alive && setState({ status: "ready", value }),
      (error: unknown) => alive && setState({ status: "error", error: errorMessage(error) }),
    );
    return () => {
      alive = false;
    };
  }, [read]);
  return state;
}

/**
 * Tous les skills qu’un agent peut recevoir : les actifs d’abord, puis ceux de l’espace, puis ceux du poste. La fiche
 * garde un nom : un skill du poste qui porte celui d’un skill de l’espace n’est pas proposé, l’espace l’emporte.
 */
const readSkills = async (): Promise<Choice[]> => {
  const list = await invoke<SkillsList | null>("skills.list");
  const sections = messages().roster.form.skillsSections;
  const space = list?.space ?? [];
  const taken = new Set(space.map((skill) => skill.name));
  const all = [...space, ...(list?.local ?? []).filter((skill) => !taken.has(skill.name))];
  const choice = (skill: Skill): Choice => ({
    id: skill.name,
    label: skill.name,
    ...(skill.folder ? { description: skill.folder } : {}),
    section: skill.active ? sections.active : skill.origin === undefined ? sections.space : sections.local,
  });
  return [...all.filter((skill) => skill.active), ...all.filter((skill) => !skill.active)].map(choice);
};

const readTriggers = async (): Promise<Choice[]> => {
  const list = await invoke<AutomationsList | null>("automations.list");
  return (list?.automations ?? [])
    .filter((item) => item.action.kind === "agent" && !item.action.page)
    .map((item) => ({ id: item.id, label: item.name }));
};

/** Les choix déjà cochés restent, même absents de la liste lue (skill retiré) : rien ne se perd sans le voir. */
function withChecked(list: Choice[], checked: readonly string[]): Choice[] {
  return [...list, ...checked.filter((id) => !list.some((item) => item.id === id)).map((id) => ({ id, label: id }))];
}

/** « Agir chez un service » comprend les brouillons : leur case se montre cochée, sans être un choix de plus. */
function shownFree(chosen: string[]): string[] {
  return chosen.includes("exterieur") ? [...new Set([...chosen, "brouillon"])] : chosen;
}

/** Tant que la case « brouillon » est comprise, le choix d’avant reste : décocher « Agir » ne la donne pas d’office. */
function chosenFree(before: string[], shown: string[]): string[] {
  const drafts = (before.includes("exterieur") ? before : shown).includes("brouillon");
  return [...shown.filter((item) => item !== "brouillon"), ...(drafts ? ["brouillon"] : [])];
}

export function AgentForm({ initial, onClose }: { initial?: RosterAgent; onClose: () => void }) {
  const t = useT();
  const f = t.roster.form;
  const [name, setName] = useState(initial?.name ?? "");
  const [mission, setMission] = useState(initial?.mission ?? "");
  const [instructions, setInstructions] = useState(initial?.instructions ?? "");
  const [skills, setSkills] = useState<string[]>(initial?.skills ?? []);
  const [capabilities, setCapabilities] = useState<string[]>(initial?.capabilities ?? [...DEFAULT_CAPABILITIES]);
  const [provider, setProvider] = useState<string>(initial?.provider ?? DEFAULT);
  const [model, setModel] = useState(initial?.model ?? "");
  const [withoutAsking, setWithoutAsking] = useState<string[]>(initial?.withoutAsking ?? []);
  const changeFree = (shown: string[]) => setWithoutAsking((before) => chosenFree(before, shown));
  const [triggers, setTriggers] = useState<string[]>(initial?.triggers ?? []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const skillChoices = useChoices(readSkills);
  const triggerChoices = useChoices(readTriggers);
  const folders = useAgentFolders(initial?.id);

  const submit = async () => {
    setBusy(true);
    setError(undefined);
    const card = {
      ...(initial ? { id: initial.id, existing: true } : {}),
      name: name.trim(),
      mission: mission.trim(),
      instructions,
      skills,
      capabilities,
      provider: provider === DEFAULT ? null : (provider as Provider),
      model: provider === DEFAULT || !model.trim() ? null : model.trim(),
      withoutAsking: withoutAsking as FreeAction[],
      triggers,
      // Absent tant que la liste n’est pas lue et changée : le cœur garde alors les dossiers tels quels (AP-16).
      ...(folders.toSave ? { folders: folders.toSave } : {}),
    };
    const attempt = async () => {
      await invoke("roster.save", card);
      notify({ title: f.saved(card.name), tone: "success" });
      onClose();
    };
    await attempt().catch((failure) => setError(errorMessage(failure)));
    setBusy(false);
  };

  const listHelp = (state: Loadable<Choice[]>, loading: string, none: string, failed: (reason: string) => string) =>
    state.status === "loading"
      ? loading
      : state.status === "error"
        ? failed(state.error)
        : state.value.length === 0
          ? none
          : undefined;
  const shown = (state: Loadable<Choice[]>, checked: string[]) =>
    withChecked(state.status === "ready" ? state.value : [], checked);

  return (
    <Modal
      isOpen
      size="lg"
      title={initial ? f.editTitle(initial.name) : f.newTitle}
      description={f.description}
      isBusy={busy}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button isDisabled={busy} onPress={onClose}>
            {f.cancel}
          </Button>
          <Button
            variant="primary"
            isPending={busy}
            isDisabled={!name.trim() || !mission.trim()}
            onPress={() => void submit()}
          >
            {f.save}
          </Button>
        </>
      }
    >
      {error ? (
        <Alert tone="danger" announce>
          {error}
        </Alert>
      ) : null}
      <TextInput label={f.name} isRequired autoFocus value={name} onChange={setName} placeholder={f.namePlaceholder} />
      <TextInput
        label={f.mission}
        isRequired
        value={mission}
        onChange={setMission}
        description={f.missionDescription}
      />
      <TextArea
        label={f.instructions}
        value={instructions}
        onChange={setInstructions}
        minRows={4}
        description={f.instructionsDescription}
      />
      <ComboBox
        label={f.skills}
        selectionMode="multiple"
        items={shown(skillChoices, skills)}
        value={skills}
        onChange={setSkills}
        placeholder={f.skillsPlaceholder}
        isLoading={skillChoices.status === "loading"}
        description={listHelp(skillChoices, f.skillsLoading, f.skillsNone, f.skillsFailed) ?? f.skillsRule}
      />
      {/* Ce que le harnais choisi ne peut pas refuser aux commandes, ou ne peut pas accorder (AP-6) : dit sous les
          skills, pas caché. */}
      {provider === "opencode" ? <Alert>{f.skillsLimitOpencode}</Alert> : null}
      {provider === "codex" && !withoutAsking.includes("espace") ? (
        <Alert tone="warning">{f.skillsLimitCodex}</Alert>
      ) : null}
      <CheckboxGroup
        label={f.capabilities}
        value={capabilities}
        onChange={setCapabilities}
        description={f.capabilitiesRule}
      >
        {AGENT_CAPABILITIES.map((id) => (
          <Checkbox key={id} value={id}>
            {(t.creation.features.items as Record<string, { label: string }>)[id]?.label ?? id}
          </Checkbox>
        ))}
      </CheckboxGroup>
      <AgentFolders name={name} state={folders.state} draft={folders.draft} onChange={folders.edit} />
      {provider === "codex" && !withoutAsking.includes("espace") && folders.draft?.length ? (
        <Alert tone="warning">{f.foldersLimitCodex}</Alert>
      ) : null}
      <Select
        label={f.provider}
        options={[
          { id: DEFAULT, label: f.providerDefault },
          ...ALL_PROVIDERS.map((id) => ({ id, label: PROVIDER_LABEL[id] })),
        ]}
        value={provider}
        onChange={(id) => setProvider(id ?? DEFAULT)}
      />
      {provider === DEFAULT ? null : (
        <TextInput label={f.model} value={model} onChange={setModel} description={f.modelDescription} />
      )}
      <CheckboxGroup label={f.withoutAsking} value={shownFree(withoutAsking)} onChange={changeFree}>
        <Checkbox value="espace">{f.workspace}</Checkbox>
        <Checkbox
          value="brouillon"
          isDisabled={withoutAsking.includes("exterieur")}
          description={withoutAsking.includes("exterieur") ? f.draftIncluded : f.draftDescription}
        >
          {f.draft}
        </Checkbox>
        <Checkbox value="exterieur">{f.external}</Checkbox>
        <Checkbox value="ecoute">{f.listening}</Checkbox>
      </CheckboxGroup>
      <CheckboxGroup
        label={f.triggers}
        value={triggers}
        onChange={setTriggers}
        description={
          listHelp(triggerChoices, f.triggersLoading, f.triggersNone, f.triggersFailed) ?? f.triggersDescription
        }
      >
        {shown(triggerChoices, triggers).map((trigger) => (
          <Checkbox key={trigger.id} value={trigger.id}>
            {trigger.label}
          </Checkbox>
        ))}
      </CheckboxGroup>
    </Modal>
  );
}
