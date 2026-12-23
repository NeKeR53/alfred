/** Une lecture en panne se dit, avec sa raison et de quoi recommencer : jamais une liste vide. */
import { Alert } from "socle-ui";
import { useT } from "../../../i18n";

export function Unread({ title, reason, onRetry }: { title: string; reason: string; onRetry: () => void }) {
  const t = useT();
  return (
    <Alert tone="danger" title={title} action={{ label: t.common.retry, onPress: onRetry }} announce>
      {reason}
    </Alert>
  );
}
