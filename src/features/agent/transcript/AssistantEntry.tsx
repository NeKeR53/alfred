/**
 * Un message d’Alfred dans le fil : la réponse d’un tour, une question posée ou une phrase dite (AP-159).
 */
import { memo } from "react";
import { ChatMessage, MessageActions, Stack } from "socle-ui";
import { useT } from "../../../i18n";
import { splitContract } from "../backgroundWork";
import { referencedLocalImages } from "../lib/chatImages";
import { referencedLocalFiles } from "../lib/conversationFileKinds";
import { formatDateTimeShort } from "../lib/delivery";
import { splitSubject } from "../model";
import { AgentMarkdown } from "./AgentMarkdown";
import { withoutAgentQuestion } from "./agentQuestions";
import { ConversationFiles } from "./ConversationFiles";
import { ConversationImages } from "./ConversationImages";
import { SaidMarkdown } from "./SaidMarkdown";
import { uniqueFiles } from "./turnFiles";

/** Horodatage court d’un message, au bout de sa rangée d’actions. */
export function Time({ value }: { value: number }) {
  return <time dateTime={new Date(value).toISOString()}>{formatDateTimeShort(value)}</time>;
}

const NO_FILES: readonly string[] = [];

/** Un message court garde ses vignettes à droite de son texte ; un tableau ou du code prend toute la largeur. */
const fitsBeside = (text: string, files: number) =>
  files > 0 && files <= 2 && text.length <= 600 && !/^\s*(?:```|~~~|\|)/m.test(text);

export const AssistantEntry = memo(function AssistantEntry({
  content,
  cwd,
  timestamp,
  files = NO_FILES,
  onQuote,
  onFork,
  conversationId,
  heard,
  say,
  anywhere,
  source,
}: {
  content: string;
  /** La phrase dite de ce texte, hors de ses marques : une question ou une phrase dite (AP-159). */
  say?: string | undefined;
  /** Elle se dit quelle que soit la conversation qui répond. */
  anywhere?: boolean;
  /** Ce qui l’a déclenchée (« Automatisation « Relevé des mails » »), à côté de l’heure. */
  source?: string | undefined;
  /** La phrase de cette réponse que le journal de la voix garde (AP-153). */
  heard?: string | undefined;
  /** La conversation : la phrase dite de la réponse s’y voit et s’y réécoute (AP-145). */
  conversationId?: string;
  cwd: string;
  timestamp?: number;
  /** Fichiers remis pendant le tour : avec ceux que le message cite. */
  files?: readonly string[];
  onQuote: (text: string) => void;
  onFork?: () => void;
}) {
  const t = useT();
  const reply = splitSubject(content);
  const shown = withoutAgentQuestion(splitContract(reply.text).text);
  const citedImages = referencedLocalImages(shown);
  const shownFiles = uniqueFiles([...referencedLocalFiles(shown), ...files]);
  const text = conversationId ? (
    <SaidMarkdown
      text={shown}
      cwd={cwd}
      conversation={conversationId}
      say={say ?? reply.say}
      heard={heard}
      {...(anywhere ? { anywhere } : {})}
    />
  ) : (
    <AgentMarkdown text={shown} cwd={cwd} />
  );
  const beside = fitsBeside(shown, shownFiles.length);
  const thumbnails = (
    <ConversationFiles
      files={shownFiles}
      label={t.agent.transcript.turnFiles}
      {...(beside ? { direction: "column" as const } : {})}
    />
  );
  return (
    <ChatMessage
      role="assistant"
      author="Alfred"
      actions={<MessageActions content={shown} onQuote={onQuote} onFork={onFork} />}
      meta={
        timestamp !== undefined && Number.isFinite(new Date(timestamp).getTime()) ? (
          source ? (
            <>
              {source} · <Time value={timestamp} />
            </>
          ) : (
            <Time value={timestamp} />
          )
        ) : (
          source
        )
      }
    >
      {beside ? (
        <Stack direction="row" gap={16} align="start">
          <Stack fill>{text}</Stack>
          {thumbnails}
        </Stack>
      ) : (
        text
      )}
      {citedImages.length || (shownFiles.length && !beside) ? (
        <Stack gap={16} padding={{ top: 12 }}>
          <ConversationImages images={citedImages} label={t.agent.transcript.citedImages} />
          {beside ? null : thumbnails}
        </Stack>
      ) : null}
    </ChatMessage>
  );
});
