/**
 * Conversations archivées : masquées de la page Agent, rien n’est effacé. On les retrouve ici, comme les agents
 * archivés de OneApp dans Réglages › Agents (`ArchivedAgentsSettings`) : les plus récemment archivées d’abord, pour
 * les restaurer ou les supprimer définitivement, avec leur brouillon.
 */

import { Archive, ArchiveRestore, Trash2 } from "lucide-react";
import { useEffect, useMemo } from "react";
import { List, SettingsPage, type SettingsSection, useConfirm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import { notify } from "../../shell/notifications";
import { useComposerDrafts } from "../agent/drafts";
import { PROVIDER_LABEL } from "../agent/harness";
import type { ConversationHeader } from "../agent/model";
import { useAgents } from "../agent/store";

/** « 4 nov. 2026, 09:12 », comme `formatDateTime` de OneApp. */
const dateTime = localDateTime({
  day: "numeric",
  month: "short",
  year: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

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

/** Section « Conversations archivées » de la rubrique Agent : les restaurer, ou les supprimer définitivement. */
export function useArchivedSection(): SettingsSection {
  const headers = useAgents((state) => state.headers);
  const ready = useAgents((state) => state.ready);
  const load = useAgents((state) => state.load);
  const unarchive = useAgents((state) => state.unarchive);
  const remove = useAgents((state) => state.remove);
  const confirm = useConfirm();
  const t = useT().agentSettings.archived;

  useEffect(() => {
    if (!ready) void load().catch(() => undefined);
  }, [ready, load]);

  const archived = useMemo(
    () =>
      headers
        .filter((header) => header.archived && header.started)
        .sort((left, right) => archivedAt(right) - archivedAt(left)),
    [headers],
  );

  const restore = async (header: ConversationHeader) => {
    try {
      await unarchive(header.id);
      notify({
        title: t.restored,
        description: t.restoredDescription(header.title),
        tone: "success",
      });
    } catch (error) {
      report(error);
    }
  };

  const removeOne = async (header: ConversationHeader) => {
    const accepted = await confirm({
      title: t.deleteTitle(header.title),
      message: t.deleteMessage,
      confirmLabel: t.deleteConfirm,
      tone: "danger",
    });
    if (!accepted) return;
    try {
      await removeWithDraft(remove, header.id);
      notify({ title: t.deleted, description: header.title, tone: "success" });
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

  const byId = new Map(archived.map((header) => [header.id, header]));

  return {
    id: "archived",
    title: archived.length ? t.titleWithCount(archived.length) : t.title,
    description: t.description,
    actions: [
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
    emptyMessage: archived.length ? undefined : t.empty,
    content: archived.length ? (
      <List
        label={t.title}
        items={archived.map((header) => ({
          id: header.id,
          title: header.title,
          subtitle: t.subtitle(PROVIDER_LABEL[header.provider], dateTime.format(archivedAt(header))),
        }))}
        itemActions={(item) => {
          const header = byId.get(item.id);
          if (!header) return [];
          return [
            {
              icon: <ArchiveRestore size={16} aria-hidden="true" />,
              label: t.unarchive(header.title),
              onPress: () => void restore(header),
            },
            {
              icon: <Trash2 size={16} aria-hidden="true" />,
              label: t.deleteOne(header.title),
              onPress: () => void removeOne(header),
            },
          ];
        }}
      />
    ) : undefined,
  };
}

/** La section seule, dans un gabarit de réglages : pour un hôte qui ne passe pas par la rubrique Agent. */
export function ArchivedConversations() {
  const section = useArchivedSection();
  const t = useT();
  return (
    <SettingsPage
      groups={[
        {
          id: "agent",
          categories: [
            {
              id: "archived",
              label: t.agentSettings.archived.title,
              icon: <Archive size={16} aria-hidden="true" />,
              sections: [section],
            },
          ],
        },
      ]}
    />
  );
}
