/**
 * Étape « Skills requis » de l’onboarding : les skills dont le module dépend (`skill`, `skills` de son `module.json`,
 * et ceux de ses dépendances). Un skill manquant se télécharge depuis un marketplace de skills et s’installe en un
 * clic, tel quel : Alfred ne l’écrit ni ne le modifie jamais.
 *
 * Chemin de chargement :
 * - premier affichage : la liste des skills, tout de suite, avec leur état connu (`modules.setup`) ;
 * - arrière-plan : l’état d’APM puis les catalogues des marketplaces de skills (cache d’APM, réseau seulement s’il
 *   manque) disent d’où vient chaque skill manquant ;
 * - requêtes : une lecture des catalogues pour tout le parcours ; une installation par source, pas une par skill ;
 * - panne : un catalogue illisible le dit dans un encart, avec « Réessayer » ; un skill introuvable aussi, avec un
 *   lien vers les skills.
 */
import { Puzzle } from "lucide-react";
import { useEffect } from "react";
import { Alert, List, PageSection } from "socle-ui";
import { useT } from "../../i18n";
import { Stack } from "../../kit";
import { invoke } from "../../lib/native";
import { type ApmStatus, apmApi, startApm, useApm } from "../skills/apm";
import type { SkillSetupStep } from "./api";

/** Où trouver un skill manquant : la source qu’APM installe, et le marketplace qui le propose. */
export interface SkillSource {
  skill: string;
  source: string;
  marketplace: string;
}

/** Les sources des skills `names`, lues dans les catalogues des marketplaces de skills (une fois, à l’ouverture). */
export function useSkillSources(names: string[], enabled: boolean) {
  const marketplaces = useApm((state) => state.marketplaces);
  const failure = useApm((state) => state.marketplacesFailure);
  useEffect(() => {
    if (!enabled) return;
    const stop = startApm();
    if (useApm.getState().marketplaces === undefined) void useApm.getState().loadMarketplaces();
    return stop;
  }, [enabled]);
  const sources = new Map<string, SkillSource>();
  for (const market of marketplaces ?? [])
    for (const plugin of market.plugins)
      for (const skill of plugin.skills)
        if (names.includes(skill) && !sources.has(skill))
          sources.set(skill, { skill, source: plugin.install, marketplace: market.name });
  return { sources, loading: marketplaces === undefined && !failure, failure };
}

/**
 * Installe les skills manquants depuis leurs marketplaces : APM d’abord s’il manque, puis une installation par source.
 * Sans source connue (APM tout juste installé, catalogues vides), les catalogues sont relus avant.
 */
export async function installSkills(names: string[], known: Map<string, SkillSource>): Promise<string[]> {
  let status: ApmStatus | undefined = useApm.getState().status;
  if (!status) {
    status = await invoke<ApmStatus>("skillsApm.status");
    useApm.setState({ status });
  }
  if (!status.installed) await apmApi.setup();
  let sources = known;
  if (names.some((name) => !sources.has(name))) {
    await useApm.getState().loadMarketplaces(true);
    sources = new Map(sources);
    for (const market of useApm.getState().marketplaces ?? [])
      for (const plugin of market.plugins)
        for (const skill of plugin.skills)
          if (names.includes(skill) && !sources.has(skill))
            sources.set(skill, { skill, source: plugin.install, marketplace: market.name });
  }
  const bySource = new Map<string, string[]>();
  for (const name of names) {
    const found = sources.get(name);
    if (found) bySource.set(found.source, [...(bySource.get(found.source) ?? []), name]);
  }
  const installed: string[] = [];
  for (const [source, skills] of bySource) {
    await apmApi.install(source, skills);
    installed.push(...skills);
  }
  return installed;
}

export function SkillsStep({
  moduleName,
  steps,
  sources,
  loading,
  failure,
  error,
  onOpenSkills,
}: {
  moduleName: string;
  steps: SkillSetupStep[];
  sources: Map<string, SkillSource>;
  loading: boolean;
  /** Catalogues illisibles. */
  failure: string | undefined;
  /** Dernier échec de l’installation. */
  error: string | undefined;
  onOpenSkills: () => void;
}) {
  const t = useT().setup.flow;
  const missing = steps.filter((step) => step.state !== "ready");
  const unknown = loading ? [] : missing.filter((step) => !sources.has(step.skill));
  return (
    <PageSection title={t.skillsTitle(moduleName)} description={t.skillsHint}>
      <Stack gap="md">
        {error ? (
          <Alert announce tone="danger" title={t.skillsNotInstalled}>
            {error}
          </Alert>
        ) : null}
        {failure ? (
          <Alert
            tone="danger"
            title={t.skillsUnreadable}
            action={{ label: t.retry, onPress: () => void useApm.getState().loadMarketplaces(true) }}
          >
            {failure}
          </Alert>
        ) : unknown.length > 0 ? (
          <Alert tone="warning" title={t.skillsUnknown} action={{ label: t.openSkills, onPress: onOpenSkills }}>
            {t.skillsUnknownHint(unknown.map((step) => step.skill).join(", "))}
          </Alert>
        ) : null}
        <List
          label={t.skillsList}
          selectionMode="none"
          leading="icon"
          items={steps.map((step) => {
            const source = sources.get(step.skill);
            const subtitle =
              step.state === "ready"
                ? t.skillReady
                : source
                  ? t.skillFrom(source.marketplace)
                  : loading
                    ? t.skillLooking
                    : t.skillNowhere;
            return {
              id: step.key,
              title: step.skill,
              subtitle: step.module === steps[0]?.module ? subtitle : `${subtitle} · ${t.usedBy(step.moduleName)}`,
              visual: <Puzzle size={16} aria-hidden="true" />,
              status:
                step.state === "ready"
                  ? { label: t.installed, tone: "success" as const }
                  : { label: t.toInstall, tone: "neutral" as const },
            };
          })}
        />
      </Stack>
    </PageSection>
  );
}
