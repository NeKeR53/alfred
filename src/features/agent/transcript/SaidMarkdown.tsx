/**
 * Un texte avec sa phrase dite (AP-145, AP-153) : celle que l’agent a marquée, sinon celle qu’Alfred en a fait entendre.
 * Voix éteinte : la phrase se voit, sans haut-parleur.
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
  /** Sans marque : la phrase du journal qui revient à ce texte (`useHeard`). */
  heard?: string | undefined;
  /** La phrase se dit quelle que soit la conversation qui répond (question ou phrase dite du fil). */
  anywhere?: boolean;
}

export function SaidMarkdown({ text, cwd, conversation, say, heard, anywhere }: Props) {
  const phrase = say ?? heard;
  const now = useVoice((state) => {
    const said = state.said;
    // Ce qui se dit peut contenir plus que ce passage (AP-159).
    return said && (anywhere ? Boolean(phrase && said.phrase.includes(phrase)) : said.conversation === conversation)
      ? said
      : undefined;
  });
  const speaks = useVoice((state) => state.status?.enabled === true && state.status.readReplies);
  useEffect(() => useVoice.getState().listenSaid(), []);
  if (!phrase) return <AgentMarkdown text={text} cwd={cwd} />;
  return (
    <AgentMarkdown
      text={text}
      cwd={cwd}
      spoken={{
        text: phrase,
        isSpeaking: Boolean(now?.speaking && now.phrase.includes(phrase)),
        ...(speaks ? { onReplay: () => void replaySaid(conversation, phrase).catch(console.warn) } : {}),
      }}
    />
  );
}
