/**
 * Fiche d’un agent (AP-6, AP-55), en modale depuis Réglages › Agents, dans l’ordre où on y pense : nom, icône, mission,
 * consignes, skills (de l’espace et du poste, sans import, AP-40) et modules (AP-100), dossiers (AP-16,
 * `AgentFolders.tsx`), outils et serveurs MCP du harnais (AP-102), autorisations et micro, automatisations, modèle. Les modules disent avec quoi il travaille, ils ne
 * ferment rien. Un skill non coché est fermé par le harnais. Les autorisations sont le mode du harnais, celui d’Alfred d’office. Tout est visible, sans texte
 * d’explication (AP-42). Une demande d’accord avant un envoi s’écrit dans les consignes (AP-95). Enregistrer vaut accord
 * (`roster.save`).
 *
 * Chemin de chargement : la fiche s’affiche tout de suite avec les champs à saisir et les modules (l’espace ouvert, déjà
 * en mémoire) ; les skills et les automatisations se lisent en parallèle et remplissent leurs listes à leur arrivée. Les
 * modèles se lisent quand un harnais est choisi, une fois par lancement ; les serveurs MCP, à l’ouverture et au changement
 * de harnais, dans un champ qui n’apparaît que s’il y en a. Une liste qui ne répond pas laisse le reste de
 * la fiche utilisable ; une liste en panne se dit sous son libellé, jamais comme une liste vide.
 */
import { useEffect, useState } from "react";
import {
  Alert,
  Avatar,
  Button,
  Checkbox,
  CheckboxGroup,
  ComboBox,
  FileUpload,
  type Hue,
  HuePicker,
  IconPicker,
  Modal,
  SegmentedControl,
  Select,
  Stack,
  Text,
  TextArea,
  TextInput,
} from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { ALL_PROVIDERS, type Autonomy, PROVIDER_LABEL, type Provider, usableProvider } from "../agent/harness";
import {
  modelOptionLabel,
  shownModelsOf,
  useAgentPreferences,
  useHarnessCatalog,
} from "../agent/panel/agentPreferences";
import { useAgents } from "../agent/store";
import { moduleSecret, useSecrets } from "../aiModels/secret";
import type { AutomationItem, AutomationsList } from "../automations/api";
import type { Skill, SkillsList } from "../skills/store";
import { AgentFolders, useAgentFolders } from "./AgentFolders";
import { AGENT_ICONS, AgentIcon } from "./agentIcon";
import { automationsOf, isAgentRun } from "./automationsOf";
import { guessIcon } from "./iconGuess";
import type { HarnessTool, RosterAgent } from "./store";

const DEFAULT = "default";
const TOOLS: HarnessTool[] = ["web", "subagents"];
const AUTONOMIES: Autonomy[] = ["auto", "ask", "strict", "workspace"];

/** D’où vient l’icône de l’agent (D-722) : la liste, le logo d’une marque, ou une image donnée. */
type IconSource = "icon" | "logo" | "image";
/** Taille maximale d’une image d’agent (`section_icons::MAX_BYTES`). */
const MAX_IMAGE = 256 * 1024;

const readDataUrl = (file: File) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error ?? new Error(file.name));
    reader.readAsDataURL(file);
  });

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

/**
 * Serveurs MCP que ce harnais donne à l’agent, tous d’office. La fiche garde ceux qu’on retire : un serveur ajouté plus
 * tard est donné. Sans serveur, ou tant que la liste n’est pas lue, le champ n’apparaît pas, sauf si la fiche en retire.
 */
function ServersField({
  provider,
  removed,
  onChange,
}: {
  provider: Provider;
  removed: string[];
  onChange: (removed: string[]) => void;
}) {
  const f = useT().roster.form;
  const cwd = useShell((state) => state.snapshot?.path ?? state.info?.home ?? "");
  const [servers, setServers] = useState<Loadable<string[]>>({ status: "loading" });
  useEffect(() => {
    if (!cwd) return;
    let alive = true;
    invoke<string[] | null>("agents.servers", { provider, cwd }).then(
      (value) => alive && setServers({ status: "ready", value: value ?? [] }),
      (error: unknown) => alive && setServers({ status: "error", error: errorMessage(error) }),
    );
    return () => {
      alive = false;
    };
  }, [provider, cwd]);
  const all = [...new Set([...(servers.status === "ready" ? servers.value : []), ...removed])];
  if (all.length === 0 && servers.status !== "error") return null;
  return (
    <ComboBox
      label={f.servers}
      selectionMode="multiple"
      items={all.map((id) => ({ id, label: id }))}
      value={all.filter((id) => !removed.includes(id))}
      onChange={(given) => onChange(all.filter((id) => !given.includes(id)))}
      isLoading={servers.status === "loading"}
      description={servers.status === "error" ? f.serversFailed(servers.error) : undefined}
    />
  );
}

export function AgentForm({ initial, onClose }: { initial?: RosterAgent; onClose: () => void }) {
  const t = useT();
  const f = t.roster.form;
  const icons: Record<string, string> = f.icons;
  const [name, setName] = useState(initial?.name ?? "");
  const [icon, setIcon] = useState<string>();
  const [source, setSource] = useState<IconSource>(initial?.iconUrl ? "logo" : "icon");
  const [brand, setBrand] = useState("");
  const [image, setImage] = useState<{ name: string; size: number; data: string }>();
  const [hue, setHue] = useState<Hue | null>(initial?.hue ?? null);
  const [mission, setMission] = useState(initial?.mission ?? "");
  const [instructions, setInstructions] = useState(initial?.instructions ?? "");
  const [skills, setSkills] = useState<string[]>(initial?.skills ?? []);
  const [modules, setModules] = useState<string[]>(initial?.modules ?? []);
  const [removedTools, setRemovedTools] = useState<HarnessTool[]>(initial?.removedTools ?? []);
  const [removedServers, setRemovedServers] = useState<string[]>(initial?.removedServers ?? []);
  const alfredProvider = useAgents((state) => state.defaults.provider);
  const [autonomy, setAutonomy] = useState<string>(initial?.autonomy ?? DEFAULT);
  const [microphone, setMicrophone] = useState(initial?.microphone ?? !initial);
  const [provider, setProvider] = useState<string>(initial?.provider ?? DEFAULT);
  const [model, setModel] = useState(initial?.model ?? "");
  const [triggers, setTriggers] = useState<string[]>(initial?.triggers ?? []);
  // Nouvel agent déjà enregistré, dont le logo a échoué : un second essai change sa fiche au lieu de le recréer.
  const [savedId, setSavedId] = useState(initial?.id);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const listIcon = initial?.icon ?? guessIcon(name, mission);
  const shownName = name.trim() || f.newTitle;
  const shownLogo = source === "icon" ? undefined : (source === "image" && image?.data) || initial?.iconUrl;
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
  const installed = useShell((state) => state.snapshot?.modules);
  const secrets = useSecrets((state) => state.listing);
  // La mention « Secret » arrive en arrière-plan ; sans réponse, les modules se choisissent quand même.
  useEffect(() => useSecrets.getState().refresh(), []);
  const moduleChoices: Choice[] = (installed ?? []).map((module) => ({
    id: module.id,
    label: module.name || module.id,
    ...(moduleSecret(secrets, module.id) ? { description: f.moduleSecret } : {}),
  }));
  const goneModules = installed ? modules.filter((id) => !installed.some((module) => module.id === id)) : [];

  // « Celui d’Alfred » : le harnais qu’Alfred lance ici.
  const harness = provider === DEFAULT ? usableProvider(alfredProvider) : (provider as Provider);

  const submit = async () => {
    setBusy(true);
    setError(undefined);
    const card = {
      ...(savedId ? { id: savedId, existing: true } : {}),
      name: name.trim(),
      // Pas choisie : le cœur garde la sienne (logo compris), ou la tire du métier.
      ...(source === "icon" && icon ? { icon } : {}),
      hue,
      mission: mission.trim(),
      instructions,
      skills,
      modules,
      removedTools,
      removedServers,
      autonomy: autonomy === DEFAULT ? null : (autonomy as Autonomy),
      microphone,
      provider: provider === DEFAULT ? null : (provider as Provider),
      model: provider === DEFAULT || !model.trim() ? null : model.trim(),
      // Une automatisation agentique dont il est responsable le lance : la fiche la prend, sinon elle tourne sous Alfred.
      triggers: [...new Set([...triggers, ...linked.filter(isAgentRun).map((item) => item.id)])],
      // Absent tant que la liste n’est pas lue et changée : le cœur garde alors les dossiers tels quels (AP-16).
      ...(folders.toSave ? { folders: folders.toSave } : {}),
    };
    // Logo, image, ou retour à une icône de la liste (D-722) : après l’enregistrement, qui donne l’identifiant.
    const look =
      source === "logo" && brand.trim()
        ? { brand: brand.trim() }
        : source === "image" && image
          ? { data: image.data }
          : source === "icon" && initial?.iconUrl
            ? { icon: icon ?? listIcon }
            : null;
    const attempt = async () => {
      const saved = await invoke<{ id: string }>("roster.save", card);
      setSavedId(saved.id);
      if (look) await invoke("roster.setLook", { id: saved.id, ...look });
      notify({ title: f.saved(card.name), tone: "success" });
      onClose();
    };
    await attempt().catch((failure) => setError(errorMessage(failure)));
    setBusy(false);
  };

  const listHelp = (
    state: Loadable<unknown[]>,
    loading: string,
    none: string | undefined,
    failed: (reason: string) => string,
  ) =>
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
            isDisabled={
              !name.trim() ||
              !mission.trim() ||
              (!initial?.iconUrl && ((source === "logo" && !brand.trim()) || (source === "image" && !image)))
            }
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
      {/* Aperçu : l’agent tel que la pastille le montre. Un logo de marque pas encore cherché garde celui d’avant. */}
      <Stack direction="row" gap={12} align="center">
        <Avatar
          name={shownName}
          size="lg"
          icon={<AgentIcon id="" icon={icon ?? listIcon} size={20} />}
          {...(hue ? { hue } : {})}
          {...(shownLogo ? { logo: shownLogo } : {})}
        />
        <Text weight="strong">{shownName}</Text>
      </Stack>
      <TextInput label={f.name} isRequired autoFocus value={name} onChange={setName} placeholder={f.namePlaceholder} />
      <SegmentedControl
        label={f.icon}
        options={[
          { value: "icon", label: f.iconSources.icon },
          { value: "logo", label: f.iconSources.logo },
          { value: "image", label: f.iconSources.image },
        ]}
        value={source}
        onChange={(value) => setSource(value as IconSource)}
      />
      {source === "icon" ? (
        <>
          <IconPicker
            label={f.icon}
            hideLabel
            size="sm"
            options={Object.keys(AGENT_ICONS).map((id) => ({
              value: id,
              label: icons[id] ?? id,
              icon: <AgentIcon id="" icon={id} size={16} />,
            }))}
            value={icon ?? listIcon}
            onChange={setIcon}
          />
          <HuePicker label={f.hue} size="sm" value={hue} onChange={setHue} />
        </>
      ) : source === "logo" ? (
        <TextInput
          label={f.brand}
          isRequired={!initial?.iconUrl}
          value={brand}
          onChange={setBrand}
          placeholder={initial?.name}
          description={f.brandHelp}
        />
      ) : (
        <FileUpload
          label={f.iconSources.image}
          isRequired={!initial?.iconUrl}
          accept={[".svg", ".png", ".webp", ".ico"]}
          maxSize={MAX_IMAGE}
          onAdd={(files) => {
            const file = files[0];
            if (!file) return;
            readDataUrl(file).then(
              (data) => setImage({ name: file.name, size: file.size, data }),
              (failure: unknown) => setError(errorMessage(failure)),
            );
          }}
          {...(image
            ? { files: [{ id: "image", name: image.name, size: image.size }], onRemove: () => setImage(undefined) }
            : {})}
        />
      )}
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
        label={f.modules}
        selectionMode="multiple"
        items={withChecked(moduleChoices, modules)}
        value={modules}
        onChange={setModules}
        placeholder={f.modulesPlaceholder}
        description={goneModules.length ? f.modulesGone(goneModules) : undefined}
      />
      <AgentFolders name={name} state={folders.state} draft={folders.draft} onChange={folders.edit} />
      <CheckboxGroup
        label={f.tools}
        orientation="horizontal"
        value={TOOLS.filter((tool) => !removedTools.includes(tool))}
        onChange={(given) => setRemovedTools(TOOLS.filter((tool) => !given.includes(tool)))}
      >
        {TOOLS.map((tool) => (
          <Checkbox key={tool} value={tool}>
            {f.toolNames[tool]}
          </Checkbox>
        ))}
      </CheckboxGroup>
      <ServersField
        key={`servers-${harness}`}
        provider={harness}
        removed={removedServers}
        onChange={setRemovedServers}
      />
      <Select
        label={f.autonomy}
        options={[
          { id: DEFAULT, label: f.autonomyOfAlfred },
          ...AUTONOMIES.map((id) => ({ id, label: t.agent.composer.autonomies[id] })),
        ]}
        value={autonomy}
        onChange={(id) => setAutonomy(id ?? DEFAULT)}
      />
      <Checkbox isSelected={microphone} onChange={setMicrophone}>
        {f.microphone}
      </Checkbox>
      <ComboBox
        label={f.triggers}
        selectionMode="multiple"
        items={automationChoices}
        value={[...new Set([...linkedIds, ...triggers])]}
        onChange={(chosen) => setTriggers(chosen.filter((id) => !linkedIds.includes(id)))}
        isLoading={automations.status === "loading"}
        description={listHelp(automations, f.triggersLoading, undefined, f.triggersFailed)}
      />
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
