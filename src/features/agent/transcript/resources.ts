import { createContext, useContext } from "react";
import type { ConversationFileActions } from "./fileActions";

/**
 * Ressources d’une conversation, reprises de `ConversationResources` de OneApp : lecture des images de l’espace de
 * travail, actions sur les fichiers de l’agent et citation dans la réponse en cours.
 */
export type ConversationResources = {
  /** Conversation montrée, et son dossier de travail. */
  conversation?: string;
  cwd?: string;
  loadImage?: (reference: string) => Promise<string>;
  files?: ConversationFileActions;
  /** Ouvre un fichier dans son onglet, à droite ; `false` si ce panneau n’est pas là : l’appelant le montre sur place. */
  openFile?: (reference: string) => boolean;
  /** Cite un passage de l’agent dans la réponse en cours. */
  quote?: (text: string) => void;
  /** Envoie ces mots à l’agent de la conversation, comme un message de l’utilisateur. */
  ask?: (text: string) => Promise<void>;
  /** Ouvre la vue d’un lien (`viewFromLink`) à droite de la conversation ; absente, ces liens restent du texte. */
  openView?: (href: string) => void;
};

export const ConversationResourcesContext = createContext<ConversationResources>({});

export function useConversationResources(): ConversationResources {
  return useContext(ConversationResourcesContext);
}
