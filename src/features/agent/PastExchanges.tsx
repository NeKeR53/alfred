import { List, Modal } from "socle-ui";
import { useT } from "../../i18n";
import { knownAgents, rosterStore } from "../roster/store";
import { conversationLabel } from "./agentLabel";
import type { ConversationHeader } from "./model";

/** Échanges passés d’un agent (AP-122) : les archives de son fil, une par mois, la plus récente d’abord. */
export function PastExchanges({
  archives,
  activeId,
  onOpen,
  onClose,
}: {
  archives: readonly ConversationHeader[];
  activeId: string;
  onOpen: (id: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const agents = knownAgents(rosterStore.useStore((state) => state.data));
  return (
    <Modal isOpen onOpenChange={(open) => !open && onClose()} title={t.agent.page.pastExchanges}>
      <List
        label={t.agent.page.pastExchanges}
        items={[...archives]
          .sort((left, right) => right.createdAt - left.createdAt)
          .map((header) => ({ id: header.id, title: conversationLabel(header, agents) }))}
        selectedKeys={archives.some(({ id }) => id === activeId) ? [activeId] : []}
        onSelectionChange={(keys) => {
          const [id] = [...keys].map(String);
          if (id && id !== activeId) onOpen(id);
        }}
      />
    </Modal>
  );
}
