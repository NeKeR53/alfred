/**
 * Fiche d’un agent, à droite de sa conversation (AP-108, docs/agents-et-pastille.md), sur `ProfilePanel` de socle-ui :
 * qui il est et comment il travaille, réglé là où il se lit. Chaque réglage part tout de suite (`agentCard.ts`). Ce qui
 * tourne et ce qui arrive est dans le suivi (`AgentActivity.tsx`). Elle s’ouvre par le bouton à côté du nom
 * (`toggleAgentProfile`).
 *
 * Alfred et Builder n’ont pas de fiche dans l’espace : la leur se lit seulement, sauf l’heure des automatisations.
 *
 * Chemin de chargement : la fiche est déjà en mémoire (`rosterStore`) et s’affiche sans attendre. Le carnet et les
 * échanges (`agentPanelData.ts`), les automatisations, les dossiers, les skills à ajouter et les noms de modèles se
 * lisent en parallèle ; chacun remplit sa place, ou y dit sa panne.
 */
import { Boxes, Folder, GraduationCap } from "lucide-react";
import { lazy, Suspense, useState } from "react";
import { Button, DropdownMenu, ProfilePanel, type ProfileTag, Stack, Text } from "socle-ui";
import { useShallow } from "zustand/react/shallow";
import { useT } from "../../../i18n";
import { cronDays, cronTime } from "../../../lib/cronTime";
import { pickFolder } from "../../../lib/native";
import { useRetain } from "../../../shell/domainStore";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { openActivity, useActivityView } from "../../activity/open";
import { rhythmLabel } from "../../activity/track";
import { fromSpace } from "../../automations/model";
import { automationsStore } from "../../automations/store";
import { isTimed } from "../../automations/timed";
import { type FolderDraft, folderLabel, folderNote, useAgentFolders } from "../../roster/AgentFolders";
import { AgentLogoIcon } from "../../roster/agentLogo";
import { automationsOf } from "../../roster/automationsOf";
import { AUTONOMIES, readSkills, useList } from "../../roster/cardChoices";
import { openAgentCard } from "../../roster/editRequest";
import { markHue } from "../../roster/markHue";
import type { RosterAgent } from "../../roster/store";
import { appliedAutonomy } from "../autonomy";
import { ALL_PROVIDERS, type Autonomy, PROVIDER_LABEL, type Provider, usableProvider } from "../harness";
import { formatDateTimeShort } from "../lib/delivery";
import { useAgents } from "../store";
import { conversationState } from "../summary";
import { alfredAutonomy } from "../threadActions";
import { changeAutomationTime, chooseHarness, chooseOnCard, saveCard, saveFolders, useChosenTimes } from "./agentCard";
import { failed, sandboxOf, sessionFill, value } from "./agentPanelData";
import {
  modelNameOf,
  modelOptionLabel,
  shownModelsOf,
  useAgentPreferences,
  useHarnessCatalog,
} from "./agentPreferences";
import { automationError } from "./automationLine";
import { ruleBlocks, withRules } from "./cardRules";
import { exchangeKindLabel, exchangeStatus, exchangeStatusLabel, isOpenMission } from "./exchanges";
import {
  isOwnWorker,
  type OpenAgent,
  useAgentPanel,
  useOpenAgent,
  useRunningWork,
  useWaitingQuestions,
} from "./openAgent";
import { TimedAutomations } from "./TimedAutomations";
import { Unread } from "./Unread";

// Le carnet (et le rendu Markdown) ne se charge qu’à son ouverture.
const NotebookModal = lazy(() => import("./NotebookModal").then((module) => ({ default: module.NotebookModal })));

/** Choix « comme Alfred » d’un menu : la fiche ne garde alors rien. */
const DEFAULT = "default";

type Panel = ReturnType<typeof useAgentPanel>;

/** Heures des automatisations de l’agent, réglées sur l’échelle ; son titre ouvre le formulaire. */
function Automations({ card }: Pick<OpenAgent, "card">) {
  const t = useT();
  const p = t.agentPanel;
  useRetain(automationsStore);
  const items = automationsStore.useStore(useShallow((state) => automationsOf(card.id, state.data?.automations ?? [])));
  const error = automationsStore.useStore((state) => (state.data ? undefined : state.error));
  const chosen = useChosenTimes();
  if (error)
    return <Unread title={p.notRead.automations} reason={error} onRetry={() => void automationsStore.refresh()} />;
  if (!items.length) return null;
  // Une fois et selon l’agenda ont leur liste (A-37, A-38) : la prochaine d’abord, les faites repliées.
  const recurring = items.filter((item) => !isTimed(item) && item.status !== "done");
  const timed = items.filter((item) => isTimed(item) || item.status === "done");
  const hours = recurring.map((item) => {
    const automation = fromSpace(item);
    const cron = item.trigger.kind === "cron" ? (chosen[item.id] ?? item.trigger.cron) : undefined;
    const time = cron && cronTime(cron);
    const rhythm = cron && time ? (cronDays(cron) ?? automation.trigger) : rhythmLabel(automation);
    const meta = [rhythm, automation.status === "paused" ? p.paused : ""].filter(Boolean).join(" · ");
    const broken = automationError(automation);
    return {
      id: item.id,
      title: item.name,
      ...(time ? { time } : {}),
      ...(meta ? { meta } : {}),
      ...(broken ? { error: broken } : {}),
      onOpen: () => {
        openActivity({ tab: "track" });
        useActivityView.getState().set({ editing: automation.key });
      },
    };
  });
  return (
    <>
      {hours.length ? (
        <ProfilePanel.Hours
          label={p.card.automations}
          items={hours}
          onTimeChange={(id, time) => {
            const item = items.find((known) => known.id === id);
            if (item) changeAutomationTime(item, time);
          }}
        />
      ) : null}
      <TimedAutomations items={timed} />
    </>
  );
}

/** Modules et skills de l’agent : une étiquette se retire, « + » en ajoute. */
function Tools({ card }: { card: RosterAgent }) {
  const t = useT();
  const p = t.agentPanel.card;
  const f = t.roster.form;
  const installed = useShell((state) => state.snapshot?.modules);
  const skills = useList(readSkills);
  const modules = card.modules ?? [];
  const given = [...new Set(card.skills)];
  const remove = (patch: Parameters<typeof chooseOnCard>[1]) => (
    <DropdownMenu.Item label={p.remove} onAction={() => chooseOnCard(card.id, patch)} />
  );
  const otherModules = (installed ?? []).filter((module) => !modules.includes(module.id));
  const otherSkills = skills.status === "ready" ? skills.value.filter((skill) => !given.includes(skill.id)) : [];
  const skillsHelp =
    skills.status === "loading"
      ? f.skillsLoading
      : skills.status === "error"
        ? f.skillsFailed(skills.error)
        : skills.value.length
          ? undefined
          : f.skillsNone;
  return (
    <ProfilePanel.Tags
      label={p.tools}
      items={[
        ...modules.map((id) => ({
          id: `module:${id}`,
          label: installed?.find((module) => module.id === id)?.name || id,
          icon: <Boxes size={14} aria-hidden="true" />,
          menu: remove({ modules: modules.filter((known) => known !== id) }),
        })),
        ...given.map((id) => ({
          id: `skill:${id}`,
          label: id,
          icon: <GraduationCap size={14} aria-hidden="true" />,
          menu: remove({ skills: given.filter((known) => known !== id) }),
        })),
      ]}
      addLabel={p.addTool}
      addMenu={
        <>
          {otherModules.length ? (
            <DropdownMenu.Section title={f.modules}>
              {otherModules.map((module) => (
                <DropdownMenu.Item
                  key={module.id}
                  id={`module:${module.id}`}
                  label={module.name || module.id}
                  onAction={() => chooseOnCard(card.id, { modules: [...modules, module.id] })}
                />
              ))}
            </DropdownMenu.Section>
          ) : null}
          {skillsHelp ? <DropdownMenu.Item id="skills" label={skillsHelp} isDisabled /> : null}
          {otherSkills.length ? (
            <DropdownMenu.Section title={f.skills}>
              {otherSkills.map((skill) => (
                <DropdownMenu.Item
                  key={skill.id}
                  id={`skill:${skill.id}`}
                  label={skill.label}
                  onAction={() => chooseOnCard(card.id, { skills: [...given, skill.id] })}
                />
              ))}
            </DropdownMenu.Section>
          ) : null}
        </>
      }
    />
  );
}

/** Ce que l’agent peut atteindre, et avec quel modèle. Alfred et Builder : à lire. */
function Access({ card, thread }: Pick<OpenAgent, "card" | "thread">) {
  const t = useT();
  const p = t.agentPanel;
  const f = t.roster.form;
  const autonomies = t.agent.composer.autonomies;
  const platform = useShell((state) => state.info?.platform ?? "");
  const home = useShell((state) => state.snapshot?.path ?? state.info?.home ?? "");
  const alfredProvider = useAgents((state) => state.defaults.provider);
  const editable = !card.builtIn;

  // Le fil d’Alfred et de Builder porte leurs réglages ; un autre agent suit sa fiche, sinon Alfred.
  const chosen = editable ? card : { provider: thread?.provider, model: thread?.model };
  const provider = chosen.provider ?? usableProvider(alfredProvider);
  const model = chosen.model ?? undefined;
  const autonomy = editable
    ? (card.autonomy ?? alfredAutonomy())
    : thread
      ? appliedAutonomy(thread, [card])
      : alfredAutonomy();
  const { models } = useHarnessCatalog(provider, thread?.cwd || home, Boolean(home));
  const visible = useAgentPreferences((state) => state.values.shownModels[provider]);
  const modelLabel = modelNameOf({ provider, model }, models, thread?.launched) ?? p.identity.defaultModel;
  const sandbox = sandboxOf(card.id, provider, autonomy, platform);
  const sandboxLabel =
    sandbox.state === "active"
      ? p.identity.sandboxActive
      : sandbox.state === "open"
        ? p.identity.sandboxOpen
        : p.identity.sandboxLimited[sandbox.reason];

  const folders = useAgentFolders(editable ? card.id : undefined);
  const given = folders.draft ?? [];
  const changeFolders = (next: FolderDraft[]) => {
    const settle = folders.edit(next);
    void saveFolders(card.id, next).then(settle, () => folders.edit(given)());
  };
  const addFolder = async () => {
    const path = await pickFolder(f.pickFolder);
    if (!path || given.some((folder) => folder.path === path)) return;
    changeFolders([...given, { path, label: folderLabel(path), writable: true }]);
  };
  const mainFolder = thread?.cwd || home;
  const mainTag: ProfileTag = {
    id: "main-folder",
    label: f.ownFolder,
    icon: <Folder size={14} aria-hidden="true" />,
    menu: (
      <DropdownMenu.Section title={mainFolder} selectionMode="single" selectedKeys={["write"]}>
        <DropdownMenu.Item id="write" label={f.readWrite} />
      </DropdownMenu.Section>
    ),
  };
  const folderTags: ProfileTag[] = given.map((folder) => ({
    id: `folder:${folder.path}`,
    label: [folder.label || folderLabel(folder.path), folderNote(f, folder, folders.troubles)]
      .filter(Boolean)
      .join(" · "),
    icon: <Folder size={14} aria-hidden="true" />,
    menu: (
      <>
        <DropdownMenu.Section
          title={folder.path}
          selectionMode="single"
          selectedKeys={[folder.writable ? "write" : "read"]}
          onSelectionChange={(keys) => {
            const writable = keys.has("write");
            if (keys.size && writable !== folder.writable)
              changeFolders(given.map((known) => (known.path === folder.path ? { ...known, writable } : known)));
          }}
        >
          <DropdownMenu.Item id="read" label={f.readOnly} />
          <DropdownMenu.Item id="write" label={f.readWrite} />
        </DropdownMenu.Section>
        <DropdownMenu.Separator />
        <DropdownMenu.Item
          label={p.card.remove}
          onAction={() => changeFolders(given.filter((known) => known.path !== folder.path))}
        />
      </>
    ),
  }));

  const choice = (selected: string, onChoose: (id: string) => void, options: { id: string; label: string }[]) => (
    <DropdownMenu.Section
      selectionMode="single"
      selectedKeys={[selected]}
      onSelectionChange={(keys) => {
        const [next] = keys;
        if (next !== undefined && next !== selected) onChoose(String(next));
      }}
    >
      {options.map((option) => (
        <DropdownMenu.Item key={option.id} {...option} />
      ))}
    </DropdownMenu.Section>
  );
  const menus = editable
    ? {
        autonomy: choice(
          card.autonomy ?? DEFAULT,
          (id) => chooseOnCard(card.id, { autonomy: id === DEFAULT ? null : (id as Autonomy) }),
          [
            { id: DEFAULT, label: f.autonomyOfAlfred },
            ...AUTONOMIES.map((mode) => ({ id: mode, label: autonomies[mode] })),
          ],
        ),
        provider: choice(
          card.provider ?? DEFAULT,
          (id) => void chooseHarness(card.id, id === DEFAULT ? null : (id as Provider), null),
          [
            { id: DEFAULT, label: f.sameAsAlfred },
            ...ALL_PROVIDERS.map((harness) => ({ id: harness, label: PROVIDER_LABEL[harness] })),
          ],
        ),
        model: choice(
          card.model ?? DEFAULT,
          // Un modèle appartient à son harnais : le choisir fixe les deux.
          (id) => void chooseHarness(card.id, provider, id === DEFAULT ? null : id),
          [
            { id: DEFAULT, label: f.providerDefault },
            ...shownModelsOf(models, visible, card.model ?? undefined).map((known) => ({
              id: known.id,
              label: modelOptionLabel(known),
            })),
          ],
        ),
      }
    : undefined;

  return (
    <>
      <ProfilePanel.Tags
        label={p.card.access}
        items={[
          ...(editable && mainFolder ? [mainTag] : []),
          ...folderTags,
          ...(folders.state.status === "loading" ? [{ id: "folders", label: f.foldersLoading }] : []),
          { id: "autonomy", label: autonomies[autonomy], ...(menus ? { menu: menus.autonomy } : {}) },
          { id: "provider", label: PROVIDER_LABEL[provider], ...(menus ? { menu: menus.provider } : {}) },
          { id: "model", label: modelLabel, ...(menus ? { menu: menus.model } : {}) },
          { id: "sandbox", label: sandboxLabel },
        ]}
        {...(editable && folders.draft
          ? {
              addLabel: f.addFolder,
              addMenu: <DropdownMenu.Item label={f.addFolder} onAction={() => void addFolder()} />,
            }
          : {})}
      />
      {folders.state.status === "error" ? (
        <Stack role="alert">
          <Text tone="danger">{f.foldersFailed(folders.state.error)}</Text>
        </Stack>
      ) : null}
    </>
  );
}

/** Carnet de l’agent : sa dernière note, et de quoi l’ouvrir. Vide, il ne se montre pas. */
function Memory({ card, panel }: { card: RosterAgent; panel: Panel }) {
  const p = useT().agentPanel.memory;
  const [open, setOpen] = useState(false);
  const error = failed(panel.data?.notebook) ?? (panel.data ? undefined : panel.error);
  const notebook = value(panel.data?.notebook);
  if (error) return <Unread title={p.notRead} reason={error} onRetry={panel.retry} />;
  if (!notebook?.notes) return null;
  const { last } = notebook;
  return (
    <ProfilePanel.Section title={p.title}>
      <Stack gap={8} align="start">
        {last?.excerpt ? <Text>{last.excerpt}</Text> : null}
        <Button size="sm" onPress={() => setOpen(true)}>
          {p.open}
        </Button>
      </Stack>
      {open ? (
        <Suspense fallback={null}>
          <NotebookModal agent={card.id} name={card.name} onClose={() => setOpen(false)} />
        </Suspense>
      ) : null}
    </ProfilePanel.Section>
  );
}

/** Missions finies et échanges avec les autres agents, le plus récent d’abord. */
function PastExchanges({ panel }: { panel: Panel }) {
  const p = useT().agentPanel;
  const error = failed(panel.data?.exchanges);
  // La panne de toute la lecture est déjà dite par le carnet.
  if (error) return <Unread title={p.notRead.exchanges} reason={error} onRetry={panel.retry} />;
  const past = (value(panel.data?.exchanges)?.items ?? []).filter((line) => !isOpenMission(line));
  if (!past.length) return null;
  return (
    <ProfilePanel.Section title={p.exchanges.title}>
      <Stack as="ul" gap={12} aria-label={p.exchanges.title}>
        {past.map((line) => {
          const status = exchangeStatusLabel(line);
          return (
            <Stack as="li" key={line.id}>
              <Text>{line.text}</Text>
              <Text size="meta" tone={exchangeStatus(line) === "failed" ? "danger" : "muted"}>
                {[exchangeKindLabel(line), status, formatDateTimeShort(line.at)].filter(Boolean).join(" · ")}
              </Text>
            </Stack>
          );
        })}
      </Stack>
    </ProfilePanel.Section>
  );
}

/** Remplissage de la session du fil, et « Repartir à neuf ». */
function useSessionGauge(threadId: string | undefined) {
  const p = useT().agentPanel.session;
  // Du fil, seulement ce que la jauge montre : un fragment reçu pendant une réponse ne redessine pas la fiche.
  const fill = useAgents((state) => {
    const loaded = threadId ? state.loaded[threadId] : undefined;
    return loaded?.turns.length ? sessionFill(loaded) : undefined;
  });
  const pending = useAgents((state) => Boolean(threadId && state.loaded[threadId]?.freshStart));
  if (!threadId || !fill) return undefined;
  const percent = Math.round(fill.ratio * 100);
  return {
    label: p.title,
    value: pending ? 0 : percent,
    valueText: pending ? p.pending : percent >= 90 ? p.nearlyFull : p.fillText(fill.turns, percent),
    action: {
      label: p.freshStart,
      ...(pending ? { disabledReason: p.pending } : {}),
      onPress: () => {
        useAgents.getState().update(threadId, { freshStart: { reason: p.freshReason, at: Date.now() } });
        notify({ title: p.freshDone, description: p.freshDoneDescription, tone: "success" });
      },
    },
  };
}

function Profile({ agent }: { agent: OpenAgent }) {
  const p = useT().agentPanel;
  const { card, thread, ownerOf } = agent;
  const panel = useAgentPanel(card.id, thread?.id);
  const work = useRunningWork(panel.data);
  const asked = useWaitingQuestions(agent).some((question) => question.agent === card.id);
  const state = useAgents((known) => (thread ? conversationState(thread, known.runtime[thread.id]) : "idle"));
  const working =
    state === "working" ||
    work.workers?.some((worker) => isOwnWorker(card.id, worker.id)) ||
    work.activities.some(
      (activity) => activity.open?.kind === "conversation" && ownerOf(activity.open.target) === card.id,
    );
  const gauge = useSessionGauge(thread?.id);
  const editable = !card.builtIn;
  const hue = markHue(card);
  return (
    <ProfilePanel
      name={card.name}
      icon={<AgentLogoIcon id={card.id} icon={card.icon} iconUrl={card.iconUrl} glyph={card.glyph} size={24} />}
      status={asked || state === "attention" ? p.states.waiting : working ? p.states.working : p.states.idle}
      {...(card.mission ? { description: card.mission } : {})}
      {...(hue ? { hue } : {})}
      {...(card.iconUrl ? { logo: true } : {})}
      {...(editable
        ? {
            // La mission tient en une phrase, sur une ligne.
            onDescriptionChange: (mission: string) =>
              saveCard(card.id, { mission: mission.replace(/\s+/g, " ").trim() }),
            ...(card.iconUrl
              ? {}
              : { onHueChange: (next: RosterAgent["hue"]) => chooseOnCard(card.id, { hue: next }) }),
          }
        : {})}
      {...(gauge ? { gauge } : {})}
    >
      <Automations card={card} />
      {editable ? <Tools card={card} /> : null}
      <Access card={card} thread={thread} />
      {editable ? (
        <ProfilePanel.Rules
          label={p.card.rules}
          rules={ruleBlocks(card.instructions).map((rule) => rule.text)}
          onChange={(rules) => saveCard(card.id, { instructions: withRules(card.instructions, rules) })}
        />
      ) : null}
      <Memory card={card} panel={panel} />
      <Stack align="start">
        <Button size="sm" onPress={() => openAgentCard(card.id)}>
          {p.card.all}
        </Button>
      </Stack>
      <PastExchanges panel={panel} />
    </ProfilePanel>
  );
}

export function AgentProfile() {
  const agent = useOpenAgent();
  // Une instance par agent : les dossiers ou une saisie de l’un ne s’affichent jamais chez l’autre.
  return <Profile key={agent.card.id} agent={agent} />;
}
