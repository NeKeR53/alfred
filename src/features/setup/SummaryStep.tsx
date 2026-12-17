/**
 * Récapitulatif de l’onboarding : tout ce qui a été fait, groupé (skills installés, comptes connectés et testés,
 * réglages, pages et leur place dans le menu, accès accordés). Ce qui reste à faire se dit en tête, dans un encart,
 * avec un lien vers son étape. Le bouton « Ouvrir <module> » est dans le pied du parcours.
 *
 * Tout se lit dans l’état déjà chargé par le parcours ; seuls les accès viennent de `setup.grant`, appelé à l’arrivée
 * sur cette étape. Un échec de cet appel se dit dans un encart, avec « Réessayer ».
 */
import { KeyRound, LayoutList, Puzzle, Settings2, ShieldCheck } from "lucide-react";
import { Fragment } from "react";
import { Alert, Link, List, type ListGroup, PageSection } from "socle-ui";
import { useT } from "../../i18n";
import { Stack } from "../../kit";
import type { Snapshot } from "../../lib/types";
import { useShortcutLabel } from "../../shell/shortcuts";
import type { ClientsOverview } from "../clients/api";
import { stateText } from "../modules/page/ModuleCliSection";
import { hostOf } from "./AccountWizard";
import { describeAiStep } from "./AiNeedStep";
import type { ModuleSetup, SetupGrant } from "./api";
import {
  accountStep,
  currentOption,
  entriesOf,
  type FlowSteps,
  needDone,
  needPlan,
  optionsOf,
  placeOf,
  SETTINGS,
  SKILLS,
  settingsDone,
  TOP,
} from "./flow";

const icon = { size: 16, "aria-hidden": true } as const;

/** Étapes qui restent à faire, dans l’ordre du parcours, avec leur titre. */
export function remainingSteps(
  flow: FlowSteps,
  setup: ModuleSetup,
  snapshot: Snapshot,
  overview: ClientsOverview | undefined,
  chosen: Record<string, string>,
) {
  const left: Array<{ id: string; title: string }> = [];
  for (const step of flow.skills) if (step.state !== "ready") left.push({ id: SKILLS, title: step.skill });
  for (const step of flow.needs) {
    if (step.optional) continue;
    const plan = needPlan(snapshot, setup, step);
    if (!needDone(plan, optionsOf(snapshot, overview, step.key), chosen[step.key]))
      left.push({ id: accountStep(step.key), title: step.label });
  }
  if (!settingsDone(flow)) left.push({ id: SETTINGS, title: "" });
  return left;
}

export function SummaryStep({
  setup,
  flow,
  snapshot,
  overview,
  chosen,
  grants,
  grantFailure,
  givenSkill,
  onRetryGrant,
  onGo,
}: {
  setup: ModuleSetup;
  flow: FlowSteps;
  snapshot: Snapshot;
  overview: ClientsOverview | undefined;
  chosen: Record<string, string>;
  /** Accès accordés à l’arrivée sur l’étape ; `undefined` pendant la demande. */
  grants: SetupGrant[] | undefined;
  grantFailure: string | undefined;
  /** Skill du module donné à l’agent à la fin du parcours. */
  givenSkill: string | undefined;
  onRetryGrant: () => void;
  onGo: (step: string) => void;
}) {
  const t = useT();
  const f = t.setup.flow;
  const paletteKeys = useShortcutLabel("palette");
  const left = remainingSteps(flow, setup, snapshot, overview, chosen);
  const labelOf = (id: string) => snapshot.sections.find((section) => section.id === id)?.label ?? id;
  const groups: ListGroup[] = [];

  if (flow.skills.length > 0)
    groups.push({
      id: "skills",
      title: f.summarySkills,
      items: flow.skills.map((step) => ({
        id: `skill:${step.key}`,
        title: step.skill,
        subtitle:
          step.skill === givenSkill ? f.skillGivenShort : step.state === "ready" ? f.skillReady : f.skillNowhere,
        visual: <Puzzle {...icon} />,
        status:
          step.state === "ready"
            ? { label: f.installed, tone: "success" as const }
            : { label: f.toInstall, tone: "warning" as const },
      })),
    });

  if (flow.needs.length > 0)
    groups.push({
      id: "accounts",
      title: f.summaryAccounts,
      items: flow.needs.map((step) => {
        const plan = needPlan(snapshot, setup, step);
        const options = optionsOf(snapshot, overview, step.key);
        const current = currentOption(plan, options, chosen[step.key]);
        const done = needDone(plan, options, chosen[step.key]);
        const name = current
          ? current.instance.label ||
            (current.client.simple ? f.yourAccount(current.client.label) : current.instance.id)
          : f.noAccount;
        return {
          id: `account:${step.key}`,
          title: step.module === setup.module ? step.label : `${step.label} · ${f.usedBy(step.moduleName)}`,
          subtitle: [name, hostOf(current?.instance.effectiveUrl ?? "")].filter(Boolean).join(" · "),
          visual: <KeyRound {...icon} />,
          status: done
            ? { label: f.connectedTested, tone: "success" as const }
            : step.optional
              ? { label: f.optionalLeft, tone: "neutral" as const }
              : { label: f.toFinish, tone: "warning" as const },
        };
      }),
    });

  if (flow.models.length > 0 || flow.tools.length > 0)
    groups.push({
      id: "settings",
      title: f.summarySettings,
      items: [
        ...flow.models.map((step) => ({
          id: `model:${step.key}`,
          title: step.label,
          subtitle: describeAiStep(step),
          visual: <Settings2 {...icon} />,
          status:
            step.state === "ready"
              ? { label: f.ready, tone: "success" as const }
              : { label: f.toFinish, tone: step.optional ? ("neutral" as const) : ("warning" as const) },
        })),
        ...flow.tools.map((tool) => ({
          id: `cli:${tool.name}`,
          title: tool.command,
          subtitle: stateText(t.modules.settings, tool),
          visual: <Settings2 {...icon} />,
          status:
            tool.state === "ok"
              ? { label: f.toolReady, tone: "success" as const }
              : { label: f.toolMissing, tone: "warning" as const },
        })),
      ],
    });

  const entries = entriesOf(snapshot, setup.module);
  if (entries.length > 0)
    groups.push({
      id: "pages",
      title: f.summaryPages,
      items: entries.map((entry) => {
        const place = placeOf(snapshot, entry.id);
        return {
          id: `page:${entry.id}`,
          title: entry.label,
          subtitle: entry.hidden ? f.offMenu(paletteKeys) : place === TOP ? f.atTop : f.after(labelOf(place)),
          visual: <LayoutList {...icon} />,
          status: entry.hidden
            ? { label: f.hiddenPage, tone: "neutral" as const }
            : { label: f.inMenu, tone: "success" as const },
        };
      }),
    });

  if (grants && grants.length > 0)
    groups.push({
      id: "access",
      title: f.summaryAccess,
      items: grants.map((grant) => ({
        id: `access:${grant.module}/${grant.client}`,
        title: f.accessOf(grant.moduleName),
        subtitle: f.accessTo(grant.label),
        visual: <ShieldCheck {...icon} />,
        status: { label: f.granted, tone: "success" as const },
      })),
    });

  return (
    <PageSection
      title={left.length === 0 ? f.allReady(setup.name) : f.almostReady}
      description={left.length === 0 ? f.summaryHint : f.summaryLeftHint}
    >
      <Stack gap="md">
        {left.length > 0 ? (
          <Alert tone="warning" title={f.leftTitle}>
            {f.leftBefore}
            {left.map((item, position) => (
              <Fragment key={`${item.id}:${item.title}`}>
                {position > 0 ? ", " : ""}
                <Link onPress={() => onGo(item.id)}>{item.id === SETTINGS ? f.stepSettings : item.title}</Link>
              </Fragment>
            ))}
            .
          </Alert>
        ) : null}
        {grantFailure ? (
          <Alert tone="danger" title={f.accessNotGranted} action={{ label: f.retry, onPress: onRetryGrant }}>
            {grantFailure}
          </Alert>
        ) : null}
        <List label={f.summaryList} selectionMode="none" leading="icon" groups={groups} />
      </Stack>
    </PageSection>
  );
}
