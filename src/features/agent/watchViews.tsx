/**
 * Les suivis à l’écran (leur relance : `watches.tsx`). Ce que la conversation attend se lit dans le panneau de droite
 * (`panel/AgentActivity.tsx`), jamais dans la conversation ni au-dessus de la saisie (demande d’Alexandre, 2026-12-28).
 */

import { useEffect, useState } from "react";
import { Button, Modal } from "socle-ui";
import { useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { onCoreCatchUp } from "../../shell/coreLag";
import { core, coreEvents } from "./core";
import { type AgentWatch, failed } from "./watches";

export type { AgentWatch } from "./watches";

/** Suivis en attente d’une conversation, avec la panne de leur lecture. La dernière liste connue reste affichée. */
export function useWatches(conversationId: string | undefined) {
  const [read, setRead] = useState<{ conversation?: string; watches: AgentWatch[]; error?: string }>({ watches: [] });
  const [attempt, setAttempt] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `attempt` relance la lecture (« Réessayer »).
  useEffect(() => {
    if (!conversationId) return;
    let alive = true;
    const load = () =>
      void core
        .agentsWatchesList<AgentWatch[] | null>({ conversation: conversationId })
        .then((list) => {
          if (!alive) return;
          const watches = (list ?? []).filter((watch) => watch.status === "waiting");
          setRead({ conversation: conversationId, watches });
        })
        .catch((error: unknown) => {
          if (!alive) return;
          const reason = errorMessage(error);
          setRead((known) => ({
            conversation: conversationId,
            watches: known.conversation === conversationId ? known.watches : [],
            error: reason,
          }));
        });
    load();
    const stop = coreEvents.agentWatches(load);
    const stopCatchUp = onCoreCatchUp(load);
    return () => {
      alive = false;
      stop();
      stopCatchUp();
    };
  }, [conversationId, attempt]);
  // Une autre conversation vient de s’ouvrir : ses suivis ne sont pas encore lus.
  const own = read.conversation === conversationId ? read : undefined;
  return { watches: own?.watches ?? [], error: own?.error, retry: () => setAttempt((count) => count + 1) };
}

const time = (ms: number) =>
  new Date(ms).toLocaleString(intlLocale(), { weekday: "short", hour: "2-digit", minute: "2-digit" });

/** Une relance prévue, ouverte depuis le panneau de droite : ce qu’elle attend, jusqu’à quand, et de quoi l’annuler. */
export function WatchModal({ watch, onClose }: { watch: AgentWatch; onClose: () => void }) {
  const t = useT();
  const cancel = () =>
    void core
      .agentsWatchesCancel({ id: watch.id })
      .then(onClose)
      .catch((error: unknown) => failed(t.agent.watches.notCancelled, error));
  return (
    <Modal
      isOpen
      size="sm"
      title={t.agent.watches.title(watch.label)}
      description={t.agent.watches.latest(time(watch.deadline))}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose}>{t.common.close}</Button>
          <Button variant="danger" onPress={cancel}>
            {t.agent.watches.cancel}
          </Button>
        </>
      }
    />
  );
}
