/**
 * Conversations archivées : masquées de la page Agent, rien n’est effacé. On les retrouve dans Réglages › Agents, les
 * plus récemment archivées d’abord, pour les reprendre ou les supprimer définitivement, avec leur brouillon.
 */

import { List, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { type SettingsSection, useConfirm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import { notify } from "../../shell/notifications";
import { conversationLabel } from "../agent/agentLabel";
import { useComposerDrafts } from "../agent/drafts";
import type { ConversationHeader } from "../agent/model";
import { useAgents } from "../agent/store";
import { AgentLogoIcon } from "../roster/agentLogo";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/store";

/** « 4 nov. 2026 ». */
const date = localDateTime({ day: "numeric", month: "short", year: "numeric" });

/** Les plus récentes d’abord ; le reste à la demande. */
const FIRST = 6;

/** Supprime la conversation puis son brouillon, comme OneApp (`deleteChatDraft`) ; un brouillon illisible part sans bruit. */
async function removeWithDraft(remove: (id: string) => Promise<void>, id: string) {
  await remove(id);
  const drafts = useComposerDrafts.getState();
  drafts.clear(id);
  await drafts.discardUnreadable(id).catch(() => undefined);
}

/** Date d’archivage, posée par le moteur des conversations ; les conversations archivées avant elle n’en ont pas. */
const archivedAt = (header: ConversationHeader) =>
  (header as ConversationHeader & { archivedAt?: number }).archivedAt ?? header.updatedAt;

const report = (error: unknown) =>
  notify({
    title: messages().agentSettings.archived.title,
    description: error instanceof Error ? error.message : messages().agentSettings.archived.actionFailed,
    tone: "error",
  });

/** Section « Conversations archivées » de Réglages › Agents, absente s’il n’y en a pas. */
export function useArchivedSection(): SettingsSection | null {
  const headers = useAgents((state) => state.headers);
  const ready = useAgents((state) => state.ready);
  const load = useAgents((state) => state.load);
  const unarchive = useAgents((state) => state.unarchive);
  const remove = useAgents((state) => state.remove);
  const confirm = useConfirm();
  const agents = knownAgents(rosterStore.useStore((state) => state.data));
  const [isFull, setFull] = useState(false);
  const strings = useT();
  const t = strings.agentSettings.archived;
  const { seeAll } = strings.common;

  useEffect(() => {
    if (!ready) void load().catch(() => undefined);
  }, [ready, load]);

  const archived = headers
    .filter((header) => header.archived && header.started)
    .sort((left, right) => archivedAt(right) - archivedAt(left));

  const restore = async (header: ConversationHeader) => {
    try {
      await unarchive(header.id);
      notify({
        title: t.restored,
        description: t.restoredDescription(conversationLabel(header, agents)),
        tone: "success",
      });
    } catch (error) {
      report(error);
    }
  };

  const removeOne = async (header: ConversationHeader) => {
    const accepted = await confirm({
      title: t.deleteTitle(conversationLabel(header, agents)),
      message: t.deleteMessage,
      confirmLabel: t.deleteConfirm,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await removeWithDraft(remove, header.id);
      notify({ title: t.deleted, description: conversationLabel(header, agents), tone: "success" });
    } catch (error) {
      report(error);
    }
  };

  const removeAll = async () => {
    const targets = [...archived];
    const attempt = async () => {
      for (const header of targets) await removeWithDraft(remove, header.id);
      notify({
        title: t.deletedAll,
        description: t.deletedCount(targets.length),
        tone: "success",
      });
    };
    await attempt().catch((error) => {
      report(error);
    });
  };

  if (!archived.length) return null;
  const shown = isFull ? archived : archived.slice(0, FIRST);
  return {
    id: "archived",
    title: t.title,
    actions: [
      {
        id: "all",
        label: seeAll(String(archived.length)),
        icon: <List size={16} aria-hidden="true" />,
        isHidden: shown.length === archived.length,
        onPress: () => setFull(true),
      },
      {
        id: "remove-all",
        label: t.deleteAll,
        danger: true,
        isHidden: archived.length < 2,
        isDisabled: !ready,
        confirm: {
          title: t.deleteAllTitle(archived.length),
          message: t.deleteAllMessage,
          confirmLabel: t.deleteAll,
        },
        onPress: removeAll,
      },
    ],
    settings: shown.map((header) => {
      const agent = agents.find((known) => known.id === (header.agent ?? ALFRED_AGENT));
      return {
        id: `archived-${header.id}`,
        type: "item",
        label: conversationLabel(header, agents),
        icon: (
          <AgentLogoIcon
            id={agent?.id ?? ""}
            icon={agent?.icon}
            iconUrl={agent?.iconUrl}
            glyph={agent?.glyph}
            size={16}
          />
        ),
        ...(agent?.hue ? { hue: agent.hue } : {}),
        isAgent: true,
        status: { text: date.format(archivedAt(header)) },
        actions: [
          { id: "restore", label: t.resume, primary: true, onPress: () => restore(header) },
          {
            id: "remove",
            label: t.deleteConfirm,
            icon: <Trash2 size={16} aria-hidden="true" />,
            onPress: () => removeOne(header),
          },
        ],
      };
    }),
  };
}
