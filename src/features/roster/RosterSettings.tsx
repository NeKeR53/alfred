/**
 * Réglages › Agents, « Vos agents » (AP-6) : Alfred, Builder (profil créateur), puis les fiches de l’espace.
 * Une fiche est active dès qu’elle est écrite, ici ou par un agent (`propose_agent`) : rien ne se valide.
 *
 * Chemin de chargement : Alfred et Builder s’affichent tout de suite (connus d’avance), les fiches de l’espace à la
 * réponse du cœur (`rosterStore`). Une lecture en panne garde la dernière liste et
 * le dit dans la section.
 */
import { Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { type Action, Alert, type GridTile, type SettingsSection, TileGrid } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { useRetain } from "../../shell/domainStore";
import { listIcon } from "../../shell/icons";
import { notify } from "../../shell/notifications";
import { isCreator, useShell } from "../../shell/store";
import { openThread } from "../agent/threadActions";
import { AgentForm } from "./AgentForm";
import { AgentLogoIcon } from "./agentLogo";
import { useAgentCardRequest } from "./editRequest";
import { BUILDER_AGENT, knownAgents, type RosterAgent, rosterStore } from "./store";

export function useRosterRubric(): { actions: Action[]; section: SettingsSection } {
  useRetain(rosterStore);
  const list = rosterStore.useStore((state) => state.data);
  const error = rosterStore.useStore((state) => state.error);
  const creator = useShell(isCreator);
  const [editing, setEditing] = useState<RosterAgent | "new">();
  // « Fiche » du panneau d’un agent (AP-17) : sa fiche s’ouvre dès que la liste la connaît.
  const requested = useAgentCardRequest((state) => state.agent);
  useEffect(() => {
    if (!requested) return;
    const agent = knownAgents(list).find((known) => known.id === requested);
    if (!agent && !list) return;
    useAgentCardRequest.setState({ agent: null });
    if (agent && !agent.builtIn) setEditing(agent);
  }, [requested, list]);
  // « Remplir la fiche » de « Nouvel agent » (AP-105) : une fiche vide, sans attendre la liste.
  const creating = useAgentCardRequest((state) => state.creating);
  useEffect(() => {
    if (!creating) return;
    useAgentCardRequest.setState({ creating: false });
    setEditing("new");
  }, [creating]);
  const t = useT();
  const s = t.roster.settings;

  const restore = async (agent: RosterAgent) => {
    try {
      await invoke("roster.restore", { id: agent.id });
    } catch (failure) {
      notify({ title: s.notRestored, description: errorMessage(failure), tone: "error" });
    }
  };

  const tellRemoved = (agent: RosterAgent, paused = 0) =>
    notify({
      title: s.removed(agent.name),
      ...(paused ? { description: s.paused(paused) } : {}),
      tone: "success",
      action: { label: s.undo, run: () => void restore(agent) },
    });

  const remove = async (agent: RosterAgent) => {
    try {
      const report = await invoke<{ paused: string[] }>("roster.remove", { id: agent.id });
      setEditing(undefined);
      tellRemoved(agent, report.paused.length);
    } catch (failure) {
      notify({ title: s.notRemoved, description: errorMessage(failure), tone: "error" });
    }
  };

  const tiles = knownAgents(list)
    .filter((agent) => agent.id !== BUILDER_AGENT || creator)
    .map(
      (agent): GridTile => ({
        id: agent.id,
        label: agent.name,
        detail: agent.error ? `${s.unreadable} : ${agent.error}` : agent.mission,
        icon: <AgentLogoIcon id={agent.id} icon={agent.icon} iconUrl={agent.iconUrl} glyph={agent.glyph} size={22} />,
        ...(agent.hue ? { hue: agent.hue } : {}),
        isAgent: true,
        // Alfred et Builder n’ont pas de fiche : leur tuile ouvre leur fil.
        onPress: () => (agent.builtIn ? void openThread(agent.id) : setEditing(agent)),
      }),
    );

  return {
    actions: [
      {
        id: "create",
        label: t.roster.start.label,
        icon: listIcon(Plus),
        primary: true,
        onPress: () => useShell.getState().setView({ kind: "newAgent" }),
      },
    ],
    section: {
      id: "roster",
      content: (
        <>
          {error ? (
            <Alert announce tone="danger" title={t.roster.listFailed}>
              {error}
            </Alert>
          ) : null}
          <TileGrid look="cards" label={s.title} tiles={tiles} filterLabel={s.find} />
          {editing ? (
            <AgentForm
              initial={editing === "new" ? undefined : editing}
              onRemove={editing === "new" ? undefined : () => remove(editing)}
              onClose={() => setEditing(undefined)}
            />
          ) : null}
        </>
      ),
    },
  };
}
