/** Ce que le changement d’espace demande aux agents, sans les citer : `src/app/register.ts` le remplit. */
export const slots: {
  /** Conversations au travail ou qui attendent une réponse : leur tour serait arrêté. */
  busyConversations: () => string[];
  /** Arrête ces conversations, puis les enregistre toutes dans l’espace quitté. */
  leaveConversations: (conversations: string[]) => Promise<void>;
} = {
  busyConversations: () => [],
  leaveConversations: () => Promise.resolve(),
};
