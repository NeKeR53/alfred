/**
 * Réglages › Automatisations : la journée, puis une ligne par travail. On le lance, on l’arrête, on le met en pause, et
 * un échec dit ce qui le répare. Chemin de chargement : ce que le Suivi a déjà lu s’affiche d’abord ; chaque domaine
 * (automatisations, tâches de fond, partages…) complète la liste à sa réponse. Une source en panne est nommée, les
 * autres restent. Les durées se comptent dans la page.
 */
import { Bot, Clock } from "lucide-react";
import { Alert, Button, EmptyState, JobList, type SettingsSection, useConfirm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { setComposerDraft } from "../agent/drafts";
import { ensureThread, openThread } from "../agent/threadActions";
import { knownAgents, rosterStore } from "../roster/store";
import { jobsOf } from "./jobs";
import { refreshAll, useTracked } from "./useTracked";

/** Ouvre le fil d’Alfred avec l’exemple dans la saisie : rien ne part sans l’utilisateur. */
async function askAlfred() {
  const t = messages().settings.activity;
  try {
    setComposerDraft(await ensureThread(), { text: t.example });
    await openThread();
  } catch (error) {
    notify({ title: t.notOpened, description: errorMessage(error), tone: "error" });
  }
}

export function useActivitySections(): SettingsSection[] {
  const t = useT();
  const s = t.settings.activity;
  const { items, complete, errors } = useTracked();
  const roster = rosterStore.useStore((state) => state.data);
  const sections = useShell((state) => state.snapshot?.sections);
  const confirm = useConfirm();
  const jobs = jobsOf(items ?? [], {
    t,
    agents: knownAgents(roster),
    sections,
    confirmRemoval: (title) =>
      confirm({
        title,
        message: t.activity.actions.withdrawMessage,
        confirmLabel: t.activity.actions.withdraw,
        tone: "danger",
      }),
  });
  return [
    ...(errors.length
      ? [
          {
            id: "problem",
            content: (
              <Alert
                tone="warning"
                title={s.readFailed}
                action={{ label: t.common.retry, onPress: () => void refreshAll() }}
              >
                {errors.join(" ")}
              </Alert>
            ),
          },
        ]
      : []),
    {
      id: "jobs",
      isLoading: !jobs.length && !complete,
      content: jobs.length ? (
        <JobList label={s.name} jobs={jobs} />
      ) : complete && !errors.length ? (
        <EmptyState
          icon={<Clock />}
          title={s.exampleTitle}
          action={
            <Button variant="primary" icon={<Bot size={16} aria-hidden="true" />} onPress={() => void askAlfred()}>
              {s.ask}
            </Button>
          }
        />
      ) : undefined,
    },
  ];
}
