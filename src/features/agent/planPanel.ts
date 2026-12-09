/**
 * Conversations dont le plan se voit déjà dans un panneau de droite ouvert (« Détails de la conversation » de la page
 * Agent, aside de la fenêtre détachée, panneau d’une page agent de module). Le panneau n’est monté qu’ouvert (AppShell
 * de socle-ui) : il s’inscrit à son montage et se retire à sa fermeture. Tant qu’il est là, la ligne de plan au-dessus
 * de la saisie (`PlanTracker`) ne s’affiche pas : le plan ne se montre pas deux fois.
 */
import { useEffect } from "react";
import { create } from "zustand";

const usePlanPanels = create<{ shown: Readonly<Record<string, number>> }>(() => ({ shown: {} }));

function count(id: string, step: 1 | -1) {
  usePlanPanels.setState(({ shown }) => {
    const next = (shown[id] ?? 0) + step;
    const { [id]: _gone, ...rest } = shown;
    return { shown: next > 0 ? { ...rest, [id]: next } : rest };
  });
}

/** Le panneau qui montre le plan de cette conversation est ouvert, tant que le composant est monté. */
export function useShowsPlanInPanel(conversationId: string | undefined) {
  useEffect(() => {
    if (!conversationId) return;
    count(conversationId, 1);
    return () => count(conversationId, -1);
  }, [conversationId]);
}

/** Le plan de cette conversation est-il déjà visible dans un panneau de droite ouvert ? */
export function usePlanInPanel(conversationId: string | undefined): boolean {
  return usePlanPanels((state) => (conversationId ? (state.shown[conversationId] ?? 0) > 0 : false));
}
