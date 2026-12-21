/**
 * Réglages › Agent, section « Vos agents » (AP-6) : Alfred, Builder (profil créateur), puis les fiches de l’espace.
 * Une fiche préparée par un agent (`propose_agent`) attend « Valider » ; une fiche créée ou modifiée ici est validée
 * par ce geste. La modification proposée d’une fiche validée (AP-20) se valide ou se refuse à part : la fiche garde
 * sa version d’ici là.
 *
 * Chemin de chargement : Alfred et Builder s’affichent tout de suite (connus d’avance), les fiches de l’espace à la
 * réponse du cœur (`rosterStore`), en squelettes avant la première. Une lecture en panne garde la dernière liste et
 * le dit dans la section.
 */
import { Check, type LucideIcon, Pencil, Plus, Trash2, X } from "lucide-react";
import { useEffect, useState } from "react";
import { Alert, type Setting, type SettingsSection, useConfirm } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { isCreator, useShell } from "../../shell/store";
import { AgentForm } from "./AgentForm";
import { AgentIcon } from "./agentIcon";
import { useAgentCardRequest } from "./editRequest";
import { BUILDER_AGENT, knownAgents, type RosterAgent, rosterStore } from "./store";

const icon = (Icon: LucideIcon) => <Icon size={16} aria-hidden="true" />;

export function useRosterSection(): SettingsSection {
  useRetain(rosterStore);
  const list = rosterStore.useStore((state) => state.data);
  const error = rosterStore.useStore((state) => state.error);
  const creator = useShell(isCreator);
  const confirm = useConfirm();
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
  const t = useT();
  const s = t.roster.settings;

  const approve = async (agent: RosterAgent) => {
    const done = agent.change ? s.changeApproved(agent.name) : s.approved(agent.name);
    try {
      await invoke("roster.approve", { id: agent.id });
      notify({ title: done, tone: "success" });
    } catch (failure) {
      notify({ title: s.notApproved, description: errorMessage(failure), tone: "error" });
    }
  };

  const decline = async (agent: RosterAgent) => {
    try {
      await invoke("roster.decline", { id: agent.id });
      notify({ title: s.changeDeclined(agent.name), tone: "success" });
    } catch (failure) {
      notify({ title: s.notDeclined, description: errorMessage(failure), tone: "error" });
    }
  };

  const remove = async (agent: RosterAgent) => {
    const accepted = await confirm({
      title: s.removeTitle(agent.name),
      message: s.removeMessage,
      confirmLabel: s.remove,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await invoke("roster.remove", { id: agent.id });
      notify({ title: s.removed(agent.name), tone: "success" });
    } catch (failure) {
      notify({ title: s.notRemoved, description: errorMessage(failure), tone: "error" });
    }
  };

  const rows: Setting[] = knownAgents(list)
    .filter((agent) => agent.id !== BUILDER_AGENT || creator)
    .map((agent) => {
      const change = agent.change?.length ? agent.change : null;
      const tags = [
        agent.error ? { label: s.unreadable, tone: "danger" as const } : null,
        !agent.error && agent.status === "pending" ? { label: s.pending, tone: "warning" as const } : null,
        !agent.error && agent.status === "valid" && change
          ? { label: s.changeProposed, tone: "warning" as const }
          : null,
        agent.id === BUILDER_AGENT ? { label: s.creatorOnly, tone: "info" as const } : null,
        agent.builtIn ? { label: s.builtIn, tone: "neutral" as const } : null,
      ]
        .filter((tag) => tag !== null)
        // Un seul état, le plus important, dans la colonne d’état : il ne change pas la hauteur de la ligne.
        .slice(0, 1);
      return {
        id: `agent-${agent.id}`,
        type: "item",
        label: agent.name,
        description:
          agent.error ??
          (change
            ? s.changeSummary(change.join(" ; "))
            : agent.status === "pending" && agent.createdBy === "agent"
              ? `${agent.mission} ${s.proposedBy}.`
              : agent.mission),
        icon: <AgentIcon id={agent.id} icon={agent.icon} size={16} />,
        tags,
        actions: agent.builtIn
          ? []
          : [
              {
                id: "approve",
                label: s.approve,
                icon: icon(Check),
                isHidden: agent.status !== "pending" || Boolean(agent.error),
                onPress: () => void approve(agent),
              },
              {
                id: "approve-change",
                label: s.approveChange,
                icon: icon(Check),
                isHidden: !change || agent.status !== "valid",
                onPress: () => void approve(agent),
              },
              {
                id: "decline-change",
                label: s.declineChange,
                icon: icon(X),
                isHidden: !change || agent.status !== "valid",
                onPress: () => void decline(agent),
              },
              { id: "edit", label: s.edit, icon: icon(Pencil), onPress: () => setEditing(agent) },
              { id: "remove", label: s.remove, icon: icon(Trash2), onPress: () => void remove(agent) },
            ],
      } satisfies Setting;
    });

  return {
    id: "roster",
    title: s.title,
    description: s.description,
    actions: [{ id: "create", label: s.create, icon: icon(Plus), onPress: () => setEditing("new") }],
    statusColumn: true,
    settings: rows,
    content: (
      <>
        {error ? (
          <Alert announce tone="danger" title={t.roster.listFailed}>
            {error}
          </Alert>
        ) : null}
        {editing ? (
          <AgentForm initial={editing === "new" ? undefined : editing} onClose={() => setEditing(undefined)} />
        ) : null}
      </>
    ),
  };
}
