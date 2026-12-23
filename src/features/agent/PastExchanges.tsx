import { Modal } from "socle-ui";
import { useT } from "../../i18n";
import { ConversationList } from "./ConversationList";
import type { ConversationHeader } from "./model";

/** Échanges passés d’un agent (AP-122) : les archives de son fil, une par mois, la plus récente d’abord. Lecture seule. */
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
  return (
    <Modal isOpen onOpenChange={(open) => !open && onClose()} title={t.agent.page.pastExchanges} size="lg">
      <ConversationList
        conversations={archives}
        activeId={activeId}
        title={t.agent.conversations}
        orderKey="agent-past"
        onOpen={onOpen}
      />
    </Modal>
  );
}
