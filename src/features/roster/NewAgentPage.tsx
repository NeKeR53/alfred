/**
 * « Nouvel agent » (AP-105), ouvert par le « + » de la section Agents : la recette « Création par la conversation » de
 * socle-ui. Une question, des réponses toutes prêtes, et la saisie pour le dire avec ses mots. La demande part dans le
 * fil d’Alfred : c’est lui qui crée l’agent (`propose_agent`), et la suite se règle avec lui. « Remplir la fiche »
 * ouvre le formulaire complet (`AgentForm`) : rien de ce qu’il règle n’a disparu.
 *
 * Chemin de chargement : la page ne lit rien. Le fil d’Alfred se cherche à l’envoi ; un fil qui ne s’ouvre pas garde la
 * demande à l’écran et le dit au-dessus de la saisie.
 */
import { CalendarDays, Mail, Newspaper, Radar, Receipt, SquarePen } from "lucide-react";
import { useState } from "react";
import { Alert, Button, ChatComposer, ChatPage, ChatTranscript, Stack, StartPrompt } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useAgents } from "../agent/store";
import { ensureThread, openThread } from "../agent/threadActions";
import { openNewAgentCard } from "./editRequest";
import { ALFRED_AGENT } from "./ids";

const icon = { size: 17, "aria-hidden": true } as const;
const STARTS = [
  { id: "mail", icon: <Mail {...icon} /> },
  { id: "meetings", icon: <CalendarDays {...icon} /> },
  { id: "watch", icon: <Radar {...icon} /> },
  { id: "invoices", icon: <Receipt {...icon} /> },
  { id: "press", icon: <Newspaper {...icon} /> },
] as const;

export default function NewAgentPage() {
  const t = useT().roster.start;
  const [text, setText] = useState("");
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);

  const ask = async (wish: string) => {
    setText(wish);
    setError(undefined);
    setPending(true);
    try {
      const thread = await ensureThread(ALFRED_AGENT);
      await openThread(ALFRED_AGENT);
      // Le fil est à l’écran : son relevé montre la demande, et l’échec d’un envoi. Une réponse en cours la met en file.
      useAgents
        .getState()
        .send(thread, { text: t.request(wish), attachments: [], contexts: [] })
        .catch((failure: unknown) => notify({ title: t.failed, description: errorMessage(failure), tone: "error" }));
    } catch (failure) {
      setError(errorMessage(failure));
      setPending(false);
    }
  };

  return (
    <ChatPage
      alerts={
        error ? (
          <Alert announce tone="danger" title={t.failed}>
            {error}
          </Alert>
        ) : undefined
      }
      composer={
        <ChatComposer
          value={text}
          onChange={setText}
          placeholder={t.placeholder}
          isPending={pending}
          onSubmit={(wish) => void ask(wish)}
        />
      }
    >
      <ChatTranscript
        label={t.label}
        empty={
          <Stack gap={16} align="center">
            <StartPrompt
              title={t.question}
              suggestions={STARTS.map((start) => ({ ...start, label: t.wishes[start.id] }))}
              isDisabled={pending}
              onSelect={(start) => void ask(start.label)}
            />
            <Button variant="subtle" icon={<SquarePen size={16} aria-hidden="true" />} onPress={openNewAgentCard}>
              {t.fill}
            </Button>
          </Stack>
        }
      />
    </ChatPage>
  );
}
