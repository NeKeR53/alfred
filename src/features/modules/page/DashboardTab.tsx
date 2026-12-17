/**
 * Page Création : le tableau des modules faits ici (`ListPage`, sous le bandeau, collé aux bords). Une ligne par
 * module : son nom, sa version, son état de publication (pas publié, modifié depuis la publication, à jour) et les
 * marketplaces où il est publié. Pas d’action dans les lignes : un clic ouvre la page du module, où sont ses actions.
 * Les modules installés depuis un marketplace sont dans Réglages > Extensions.
 *
 * Chemin de chargement : les lignes s’affichent tout de suite avec l’espace déjà connu (`snapshot.modules`) ; la fiche
 * des modules (`modules.overview`, locale, une commande pour tous) remplit l’état et les marketplaces à son arrivée.
 * Tant qu’elle n’a pas répondu, ces deux cases restent vides ; une fiche en échec le dit au-dessus des lignes.
 */
import { useEffect } from "react";
import { ListPage, type ListPageColumn, type StatusMap } from "socle-ui";
import { type AlfredMessages, useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { useShell } from "../../../shell/store";
import { type ModuleOverview, useModules } from "../store";
import { isOwn, PUBLICATION_TONES, type PublicationState, publicationState } from "./creation/facts";
import { useModulesPage } from "./open";

export { compareVersions } from "./creation/facts";

/** Le contenu d’un module, en court : « 3 pages · 2 fonctions · 1 automatisation · 2 skills · agent imposé ». */
export function contentLine(t: AlfredMessages, summary: ModuleSummary | undefined, module: ModuleOverview): string {
  const d = t.modules.creator.dashboard.content;
  const automations = summary ? summary.schedules.length + summary.webhooks.length : 0;
  const skills = new Set([...(module.skill ? [module.skill.name] : []), ...(module.skills ?? [])]).size;
  const parts = [
    summary?.pages ? d.pages(summary.pages) : null,
    summary?.functions ? d.functions(summary.functions) : null,
    automations ? d.automations(automations) : null,
    skills ? d.skills(skills) : null,
    summary?.agent ? d.agent : null,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : d.empty;
}

interface Row {
  id: string;
  name: string;
  version: string;
  state: string;
  marketplace: string;
  [key: string]: unknown;
}

const STATES: PublicationState[] = ["notPublished", "changed", "upToDate"];

export default function DashboardTab() {
  const t = useT().creation.list;
  const modules = useShell((state) => state.snapshot?.modules);
  const overview = useModules((state) => state.overview);
  const error = useModules((state) => state.error);
  const updatedAt = useModules((state) => state.updatedAt);

  // La fiche des modules se lit si personne ne l’a encore lue ; sinon la dernière connue s’affiche.
  useEffect(() => {
    if (!useModules.getState().overview) void useModules.getState().reload();
  }, []);

  const entryOf = (id: string) => overview?.find((candidate) => candidate.module === id);
  // Un module fait ici : d’après la fiche quand elle est là, sinon d’après l’espace (sans provenance).
  const mine = modules?.filter((module) => {
    const entry = entryOf(module.id);
    return entry ? isOwn(entry) : module.origin === null;
  });
  const rows: Row[] | undefined = mine?.map((module) => {
    const entry = entryOf(module.id);
    return {
      id: module.id,
      name: entry?.name ?? module.name,
      version: entry?.version ?? module.version,
      state: entry ? t.states[publicationState(entry)] : "",
      marketplace: (entry?.publications ?? []).map((publication) => publication.marketplaceName).join(", "),
    };
  });
  const statuses: StatusMap = Object.fromEntries(
    STATES.map((state) => [t.states[state], { label: t.states[state], tone: PUBLICATION_TONES[state] }]),
  );
  const columns: ListPageColumn<Row>[] = [
    { id: "name", label: t.columns.name },
    { id: "version", label: t.columns.version },
    { id: "state", label: t.columns.state, type: "status", statuses },
    { id: "marketplace", label: t.columns.marketplace, priority: 1 },
  ];
  const open = (row: Row | null) => {
    if (row) useModulesPage.setState({ tab: "dashboard", opened: row.id });
  };

  return (
    <ListPage<Row>
      title={t.title}
      storageId="creation/modules"
      rows={rows}
      columns={columns}
      itemName={t.itemName}
      // Pas de pied qui compte : le nombre se voit dans le tableau (D-665).
      count={false}
      search={{ label: t.search }}
      filters={[
        {
          id: "state",
          label: t.filter,
          allLabel: t.allStates,
          options: STATES.map((state) => ({ id: t.states[state], label: t.states[state] })),
        },
      ]}
      selectedId={null}
      onSelect={open}
      onOpen={open}
      actions={[
        {
          id: "refresh",
          kind: "refresh",
          label: t.refresh,
          onPress: () => useModules.getState().reload(),
        },
      ]}
      empty={{ title: t.empty, description: t.emptyHint }}
      hasError={error !== undefined && overview === undefined}
      onRetry={() => void useModules.getState().reload()}
      {...(updatedAt ? { updatedAt } : {})}
    />
  );
}
