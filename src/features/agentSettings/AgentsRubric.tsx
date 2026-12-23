/**
 * Réglages › Agents : vos agents, ce qu’un agent fait sans demander, la pause qui le fait repartir à neuf, puis les
 * conversations archivées. Chargement : Alfred d’abord, les fiches de l’espace à la réponse du cœur ; les archives
 * viennent après, sans retenir le reste.
 */
import { Bot, Folder, Globe } from "lucide-react";
import { ChoiceDrawing } from "socle-ui";
import { useT } from "../../i18n";
import type { RubricView } from "../../shell/types";
import type { Autonomy } from "../agent/harness";
import { useAgentPreferences, usePreferences } from "../agent/panel/agentPreferences";
import { sessionHoursOf } from "../agent/thread";
import { useRosterRubric } from "../roster/RosterSettings";
import { useArchivedSection } from "./ArchivedConversations";
import { useAgentDefaults } from "./defaults";

/** Pauses permises avant une session neuve (AP-15), en heures. */
const SESSION_HOURS = [1, 3, 6, 12, 24];

/** Trois dessins : l’agent, ses dossiers, le reste. Un « ? » vous demande. */
const RIGHTS: { id: Exclude<Autonomy, "workspace">; asks: [folders: boolean, elsewhere: boolean] }[] = [
  { id: "strict", asks: [true, true] },
  { id: "ask", asks: [false, true] },
  { id: "auto", asks: [false, false] },
];

export function useAgentsRubric(): RubricView {
  const { actions, section } = useRosterRubric();
  const { defaults, save } = useAgentDefaults();
  const { sessionHours } = usePreferences();
  const status = useAgentPreferences((state) => state.status);
  const savePreference = useAgentPreferences((state) => state.save);
  const archived = useArchivedSection();
  const a = useT().agentSettings;
  const hours = sessionHoursOf(sessionHours);
  // Une durée d’avant, hors de l’échelle, se montre au cran qui la suit.
  const stop = SESSION_HOURS.findIndex((allowed) => allowed >= hours);

  return {
    actions,
    sections: [
      section,
      {
        id: "rights",
        settings: [
          {
            id: "autonomy",
            type: "choice",
            display: "tiles",
            label: a.rights.title,
            description: a.rights.description,
            value: defaults.autonomy,
            options: RIGHTS.map(({ id, asks: [folders, elsewhere] }) => ({
              id,
              label: a.rights[id],
              visual: (
                <ChoiceDrawing
                  type="path"
                  icon={<Bot aria-hidden="true" />}
                  stops={[
                    { icon: <Folder aria-hidden="true" />, isAsked: folders },
                    { icon: <Globe aria-hidden="true" />, isAsked: elsewhere },
                  ]}
                />
              ),
            })),
            onChange: (value) => save({ ...defaults, autonomy: value as Autonomy }),
          },
        ],
      },
      {
        id: "sessions",
        settings: [
          {
            id: "session-hours",
            type: "slider",
            label: a.pause,
            minValue: 0,
            maxValue: SESSION_HOURS.length - 1,
            step: 1,
            value: stop < 0 ? SESSION_HOURS.length - 1 : stop,
            formatValue: (index) => a.hours(SESSION_HOURS[index] ?? hours),
            isDisabled: status === "loading",
            onChange: (index) => savePreference("sessionHours", SESSION_HOURS[index] ?? hours),
          },
        ],
      },
      ...(archived ? [archived] : []),
    ],
  };
}
