/**
 * Fiche d’un agent (AP-6, AP-55), en modale depuis Réglages › Agents, dans l’ordre où on y pense : nom, icône, mission,
 * consignes, skills (de l’espace et du poste, sans import, AP-40 ; `agent_skill_fence.rs` refuse les autres), accès aux
 * capacités d’Alfred (AP-14), dossiers (AP-16, `AgentFolders.tsx`), automatisations, limites et modèle. Tout est
 * visible, sans texte d’explication (AP-42). Un nouvel agent a tous les accès et aucune limite (AP-44). La mémoire n’est
 * pas un choix : elle est à tout agent. Enregistrer vaut accord (`roster.save`).
 *
 * Chemin de chargement : la fiche s’affiche tout de suite avec les champs à saisir et les capacités (connues
 * d’avance : le catalogue) ; les skills et les automatisations se lisent en parallèle et remplissent leurs listes à
 * leur arrivée. Les modèles se lisent quand un harnais est choisi, une fois par lancement. Une liste qui ne répond pas laisse le reste de
 * la fiche utilisable ; une liste en panne se dit sous son libellé, jamais comme une liste vide.
 */
import { useEffect, useState } from "react";
import { Alert, Button, ComboBox, IconPicker, Modal, Select, TextArea, TextInput } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ALL_PROVIDERS, PROVIDER_LABEL, type Provider } from "../agent/harness";
import {
  modelOptionLabel,
  shownModelsOf,
  useAgentPreferences,
  useHarnessCatalog,
} from "../agent/panel/agentPreferences";
import type { AutomationItem, AutomationsList } from "../automations/api";
import type { Skill, SkillsList } from "../skills/store";
import { AgentFolders, useAgentFolders } from "./AgentFolders";
import { AGENT_ICONS, AgentIcon } from "./agentIcon";
import { automationsOf, isAgentRun } from "./automationsOf";
import { AGENT_CAPABILITIES, DEFAULT_CAPABILITIES } from "./capabilities";
import { guessIcon } from "./iconGuess";
import { freeOf, LIMITS, limitsOf, nextLimits } from "./limits";
import type { RosterAgent } from "./store";

const DEFAULT = "default";

type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "error"; error: string };

interface Choice {
  id: string;
  label: string;
  /** Skill : d’où il vient (son dossier sur le poste), et son groupe dans la liste. */
  description?: string;
  section?: string;
  /** Automatisation liée à l’agent hors de sa fiche : elle se change dans Activité. */
  isDisabled?: boolean;
}

/** Une liste lue à l’ouverture de la fiche ; la fermeture l’oublie. */
function useList<T>(read: () => Promise<T[]>): Loadable<T[]> {
  const [state, setState] = useState<Loadable<T[]>>({ status: "loading" });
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

const readAutomations = async (): Promise<AutomationItem[]> =>
  (await invoke<AutomationsList | null>("automations.list"))?.automations ?? [];

/** Les choix déjà cochés restent, même absents de la liste lue (skill retiré) : rien ne se perd sans le voir. */
function withChecked(list: readonly Choice[], checked: readonly string[]): Choice[] {
  return [...list, ...checked.filter((id) => !list.some((item) => item.id === id)).map((id) => ({ id, label: id }))];
}

/**
 * Modèle de l’agent, parmi ceux du harnais choisi que les Réglages affichent. Une liste lente ou en panne n’empêche pas
 * de garder le modèle de la fiche, ni d’en taper un.
 */
function ModelField({
  provider,
  value,
  onChange,
}: {
  provider: Provider;
  value: string;
  onChange: (model: string) => void;
}) {
  const f = useT().roster.form;
  const cwd = useShell((state) => state.snapshot?.path ?? state.info?.home ?? "");
  const shown = useAgentPreferences((state) => state.values.shownModels[provider]);
  const { models, loading, error } = useHarnessCatalog(provider, cwd);
  const choices: Choice[] = shownModelsOf(models, shown, value || undefined).map((model) => ({
    id: model.id,
    label: modelOptionLabel(model),
    // OpenCode passe par plusieurs services, qui peuvent offrir le même modèle.
    ...(provider === "opencode" && model.id.includes("/") ? { section: model.id.slice(0, model.id.indexOf("/")) } : {}),
  }));
  return (
    <ComboBox
      label={f.model}
      items={withChecked([{ id: DEFAULT, label: f.providerDefault }, ...choices], value ? [value] : [])}
      value={value || DEFAULT}
      onChange={(id) => onChange(id && id !== DEFAULT ? id : "")}
      allowsCustomValue
      onCreate={(text) => ({ id: text, label: text })}
      isLoading={loading}
      loadError={error}
    />
  );
}

export function AgentForm({ initial, onClose }: { initial?: RosterAgent; onClose: () => void }) {
  const t = useT();
  const f = t.roster.form;
  const features: Record<string, { label: string } | undefined> = t.creation.features.items;
  const icons: Record<string, string> = f.icons;
  const [name, setName] = useState(initial?.name ?? "");
  const [icon, setIcon] = useState<string>();
  const [mission, setMission] = useState(initial?.mission ?? "");
  const [instructions, setInstructions] = useState(initial?.instructions ?? "");
  const [skills, setSkills] = useState<string[]>(initial?.skills ?? []);
  const [capabilities, setCapabilities] = useState<string[]>(
    initial?.capabilities ?? [...(initial ? DEFAULT_CAPABILITIES : AGENT_CAPABILITIES)],
  );
  const [provider, setProvider] = useState<string>(initial?.provider ?? DEFAULT);
  const [model, setModel] = useState(initial?.model ?? "");
  // Un nouvel agent n’a aucune limite (AP-44).
  const [limits, setLimits] = useState<string[]>(initial ? limitsOf(initial.withoutAsking) : []);
  const [triggers, setTriggers] = useState<string[]>(initial?.triggers ?? []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const skillChoices = useList(readSkills);
  const automations = useList(readAutomations);
  const read = automations.status === "ready" ? automations.value : [];
  // Les siennes sans passer par sa fiche (responsable choisi, étape agent) : montrées cochées, comme dans son panneau.
  // Elles se changent dans Activité.
  const linked = initial
    ? automationsOf({ id: initial.id, triggers: [] }, [], read).filter((item) => !initial.triggers.includes(item.id))
    : [];
  const linkedIds = linked.map((item) => item.id);
  const automationChoices = withChecked(
    [...linked, ...read.filter((item) => isAgentRun(item) && !linkedIds.includes(item.id))].map((item) => ({
      id: item.id,
      label: item.name,
      isDisabled: linkedIds.includes(item.id),
    })),
    triggers,
  );
  const folders = useAgentFolders(initial?.id);

  const submit = async () => {
    setBusy(true);
    setError(undefined);
    const card = {
      ...(initial ? { id: initial.id, existing: true } : {}),
      name: name.trim(),
      // Pas choisie : le cœur garde la sienne, ou la tire du métier.
      ...(icon ? { icon } : {}),
      mission: mission.trim(),
      instructions,
      skills,
      capabilities,
      provider: provider === DEFAULT ? null : (provider as Provider),
      model: provider === DEFAULT || !model.trim() ? null : model.trim(),
      withoutAsking: freeOf(limits),
      // Une automatisation agentique dont il est responsable le lance : la fiche la prend, sinon elle tourne sous Alfred.
      triggers: [...new Set([...triggers, ...linked.filter(isAgentRun).map((item) => item.id)])],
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

  const listHelp = (state: Loadable<unknown[]>, loading: string, none: string, failed: (reason: string) => string) =>
    state.status === "loading"
      ? loading
      : state.status === "error"
        ? failed(state.error)
        : state.value.length === 0
          ? none
          : undefined;

  return (
    <Modal
      isOpen
      size="lg"
      title={initial ? f.editTitle(initial.name) : f.newTitle}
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
      <IconPicker
        label={f.icon}
        size="sm"
        options={Object.keys(AGENT_ICONS).map((id) => ({
          value: id,
          label: icons[id] ?? id,
          icon: <AgentIcon id="" icon={id} size={16} />,
        }))}
        value={icon ?? initial?.icon ?? guessIcon(name, mission)}
        onChange={setIcon}
      />
      <TextInput label={f.mission} isRequired value={mission} onChange={setMission} />
      <TextArea label={f.instructions} value={instructions} onChange={setInstructions} minRows={4} />
      <ComboBox
        label={f.skills}
        selectionMode="multiple"
        items={withChecked(skillChoices.status === "ready" ? skillChoices.value : [], skills)}
        value={skills}
        onChange={setSkills}
        placeholder={f.skillsPlaceholder}
        isLoading={skillChoices.status === "loading"}
        description={listHelp(skillChoices, f.skillsLoading, f.skillsNone, f.skillsFailed)}
      />
      <ComboBox
        label={f.capabilities}
        selectionMode="multiple"
        items={withChecked(
          AGENT_CAPABILITIES.map((id) => ({ id, label: features[id]?.label ?? id })),
          capabilities,
        )}
        value={capabilities}
        onChange={setCapabilities}
      />
      <AgentFolders name={name} state={folders.state} draft={folders.draft} onChange={folders.edit} />
      <ComboBox
        label={f.triggers}
        selectionMode="multiple"
        items={automationChoices}
        value={[...new Set([...linkedIds, ...triggers])]}
        onChange={(chosen) => setTriggers(chosen.filter((id) => !linkedIds.includes(id)))}
        isLoading={automations.status === "loading"}
        description={listHelp(automations, f.triggersLoading, f.triggersNone, f.triggersFailed)}
      />
      <ComboBox
        label={f.limits}
        selectionMode="multiple"
        items={LIMITS.map((id) => ({ id, ...f.limitItems[id] }))}
        value={limits}
        onChange={(chosen) => setLimits(nextLimits(limits, chosen))}
        placeholder={f.limitsNone}
      />
      {/* Ce que ce harnais ne peut pas refuser aux commandes (AP-6) : dit, pas caché. */}
      {provider === "codex" && limits.includes("espace") ? <Alert tone="warning">{f.limitCodex}</Alert> : null}
      <Select
        label={f.provider}
        options={[
          { id: DEFAULT, label: f.sameAsAlfred },
          ...ALL_PROVIDERS.map((id) => ({ id, label: PROVIDER_LABEL[id] })),
        ]}
        value={provider}
        onChange={(id) => {
          setProvider(id ?? DEFAULT);
          // Un modèle n’existe que chez son harnais ; revenir au harnais de la fiche rend le sien.
          setModel(id === initial?.provider ? (initial?.model ?? "") : "");
        }}
      />
      {provider === DEFAULT ? null : (
        <ModelField key={provider} provider={provider as Provider} value={model} onChange={setModel} />
      )}
    </Modal>
  );
}
