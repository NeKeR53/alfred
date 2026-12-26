/**
 * La réponse finale d’un tour, avec sa phrase dite (AP-145) : celle que l’agent a marquée, sinon celle qu’Alfred dit en ce
 * moment de cette conversation. Voix éteinte : la phrase se voit, sans haut-parleur.
 *
 * Chemin de chargement : le texte s’affiche tout de suite ; l’état de la voix se lit après, sans le déplacer.
 */
import { useEffect } from "react";
import { replaySaid } from "../../voice/api";
import { useVoice } from "../../voice/store";
import { AgentMarkdown } from "./AgentMarkdown";

interface Props {
  text: string;
  cwd: string;
  conversation: string;
  /** La phrase marquée dans la réponse. */
  say?: string | undefined;
}

export function SaidMarkdown({ text, cwd, conversation, say }: Props) {
  const heard = useVoice((state) => (state.said?.conversation === conversation ? state.said : undefined));
  const speaks = useVoice((state) => state.status?.enabled === true && state.status.readReplies);
  useEffect(() => useVoice.getState().listenSaid(), []);
  // Dite sans marque : la phrase entendue se retrouve dans le texte.
  const phrase = say ?? (heard && text.includes(heard.phrase) ? heard.phrase : undefined);
  if (!phrase) return <AgentMarkdown text={text} cwd={cwd} />;
  return (
    <AgentMarkdown
      text={text}
      cwd={cwd}
      spoken={{
        text: phrase,
        isSpeaking: Boolean(heard?.speaking && heard.phrase.includes(phrase)),
        ...(speaks ? { onReplay: () => void replaySaid(conversation, phrase).catch(console.warn) } : {}),
      }}
    />
  );
}
