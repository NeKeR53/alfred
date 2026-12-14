/**
 * Contenu d’un module, en sections, partagé en deux. L’usage (Réglages → Modules) : les comptes de ses services,
 * chacun avec les pages qui s’en servent. La création (vue « Création » de sa fiche) : vos pages qui viennent du
 * module, avec leurs onglets et de quoi en ajouter, ses données d’exemple, puis ses fonctions rangées par service.
 * Rien de vide ne s’affiche.
 */
import type { SettingsSection } from "socle-ui";
import { useT } from "../../i18n";
import type { ModuleSummary, ResolvedFunction, Snapshot } from "../../lib/types";
import { accountUsers, usageSentence } from "../clients/AccountPages";
import type { ClientNeedItem } from "../clients/api";
import { templateOf } from "../clients/fromTemplate";
import { serviceSection } from "../clients/ServiceBlock";
import type { ServiceEditing } from "../clients/ServiceEditor";
import type { ClientsController } from "../clients/useClients";
import { useFunctionSections } from "../functions/ModuleFunctions";
import { useFunctionTests } from "../functions/tests";
import { ExampleModePart, hasExampleMode } from "./ExampleModePart";
import { listing } from "./ModulePages";
import { ModuleUserPages, needKey } from "./ModuleUserPages";
import { userPagesOf } from "./menuApi";

/**
 * Range les fonctions du module sous ses services : chacune sous ceux qu’elle déclare (`uses.clients`) ; sans
 * déclaration, sous le service du module s’il n’en a qu’un (comme `check`, qui tient alors la fonction pour un
 * relais vers ce service). Le reste est « autres ».
 */
export function groupFunctions(
  functions: ResolvedFunction[],
  services: string[],
): { byService: Map<string, ResolvedFunction[]>; others: ResolvedFunction[] } {
  const byService = new Map(services.map((id) => [id, [] as ResolvedFunction[]]));
  const others: ResolvedFunction[] = [];
  for (const fn of functions) {
    const declared = (fn.uses.clients ?? []).filter((id) => byService.has(id));
    const targets =
      declared.length > 0 ? declared : (fn.uses.clients ?? []).length === 0 && services.length === 1 ? services : [];
    if (targets.length === 0) others.push(fn);
    for (const id of targets) byService.get(id)?.push(fn);
  }
  return { byService, others };
}

/**
 * Une page de l’espace appelle-t-elle cette fonction ? Une page le déclare dans `uses.functions`, par son identifiant
 * (`resumer`, dans son module) ou sa référence (`reunions/resumer`). Panneaux et pages des Réglages comptent aussi. Une
 * page agent compte pour les fonctions qu’elle offre (`agent.functions`), et, dans son module, pour celles du skill du
 * module, que son agent lance sans les offrir.
 */
export function calledByPages(snapshot: Snapshot, fn: ResolvedFunction): boolean {
  const pages = [...snapshot.sections.flatMap((section) => section.pages), ...snapshot.settingsPages].flatMap((page) =>
    page.panel ? [page, page.panel] : [page],
  );
  const names = (used: string, module: string) => used === fn.reference || (module === fn.module && used === fn.id);
  return pages.some(
    (page) =>
      (page.uses?.functions ?? []).some((used) => names(used, page.module)) ||
      (page.agent !== undefined &&
        ((Boolean(fn.skill) && page.module === fn.module) ||
          page.agent.functions.some((used) => names(typeof used === "string" ? used : used.name, page.module)))),
  );
}

/** Sections du contenu d’un module ouvert : `usage` (comptes, une section par service), `creation` (pages, exemple, fonctions). */
export function useModuleContentSections({
  module,
  modules,
  snapshot,
  services,
  onEditService,
  hidden,
  nameOf,
}: {
  module: ModuleSummary | undefined;
  modules: ModuleSummary[];
  snapshot: Snapshot | null;
  services: ClientsController;
  onEditService: (editing: ServiceEditing) => void;
  /** Module désactivé : ses pages n’apparaissent pas dans le menu. */
  hidden: boolean;
  nameOf: (module: string) => string;
}): { usage: SettingsSection[]; creation: SettingsSection[] } {
  const t = useT();
  const { tests } = useFunctionTests(module?.id ?? "");
  const functions = module ? (snapshot?.functions.filter((fn) => fn.module === module.id) ?? []) : [];
  const overview = services.overview;
  const needs: ClientNeedItem[] = module ? (overview?.needs.filter((need) => need.module === module.id) ?? []) : [];
  const { byService, others } = groupFunctions(
    functions,
    overview ? needs.map((need) => need.id) : (module?.clients.map((need) => need.id) ?? []),
  );
  const serviceNames = needs.filter((need) => (byService.get(need.id) ?? []).length > 0);
  const functionSections = useFunctionSections(
    module,
    [
      ...serviceNames.map((need) => ({
        key: need.key,
        label: t.modules.contents.functionsWith(need.label),
        functions: byService.get(need.id) ?? [],
      })),
      {
        key: "autres",
        label: serviceNames.length > 0 ? t.modules.contents.noService : t.modules.contents.functions,
        functions: others,
      },
    ],
    tests,
    snapshot ? (fn) => calledByPages(snapshot, fn) : undefined,
  );
  if (!module) return { usage: [], creation: [] };

  const entries = snapshot ? userPagesOf(snapshot, module.id) : [];
  const templates = (snapshot?.templates ?? []).filter((template) => template.module === module.id);
  // Les services du module, puis ceux de ses dépendances dont un de ses modèles se sert.
  const dependencyNeeds = [
    ...new Set(
      templates.flatMap((template) =>
        template.needs.filter((need) => need.includes("/")).map((need) => needKey(module.id, need)),
      ),
    ),
  ];
  const shownNeeds = [
    ...needs.map((need) => need.key),
    ...dependencyNeeds.filter((key) => !needs.some((need) => need.key === key)),
  ];
  const loadingText =
    overview === undefined
      ? services.error
        ? t.modules.contents.accountsFailed(services.error)
        : t.modules.contents.accountsLoading
      : undefined;
  const usedBy =
    module.requiredBy.length > 0
      ? t.modules.contents.usedBy(listing(t, module.requiredBy.map(nameOf)), module.requiredBy.length)
      : undefined;

  const sections: SettingsSection[] = [];
  const usage: SettingsSection[] = [];
  if ((entries.length > 0 || templates.length > 0) && snapshot) {
    sections.push({
      id: "pages",
      title: t.modules.contents.pages,
      content: (
        <ModuleUserPages
          module={module}
          modules={modules}
          snapshot={snapshot}
          entries={entries}
          services={services}
          onEdit={onEditService}
          disabled={hidden}
          loading={loadingText}
        />
      ),
    });
  }
  if (overview === undefined && (shownNeeds.length > 0 || module.clients.length > 0)) {
    usage.push({
      id: "services",
      title: t.modules.contents.accounts,
      emptyMessage: loadingText,
    });
  } else if (overview && shownNeeds.length > 0) {
    usage.push({
      id: "services",
      title: t.modules.contents.accounts,
    });
    for (const key of shownNeeds) {
      const need = overview.needs.find((candidate) => candidate.key === key);
      if (!need) continue;
      const client = overview.clients.find((candidate) => candidate.id === need.client);
      usage.push(
        serviceSection({
          need,
          client,
          template: templateOf(modules, need.module, need.id),
          help:
            modules.find((item) => item.id === need.module)?.clients.find((item) => item.id === need.id)?.help ||
            undefined,
          controller: services,
          onEdit: onEditService,
          purpose: need.module !== module.id ? t.modules.contents.dependencyService(need.moduleName) : usedBy,
          describeInstance:
            client && !client.simple
              ? (instance) => usageSentence(accountUsers(snapshot, client.id, instance))
              : undefined,
        }),
      );
    }
  }
  if (snapshot && hasExampleMode(module, snapshot)) {
    sections.push({ id: "examples", content: <ExampleModePart module={module} snapshot={snapshot} /> });
  }
  return { usage, creation: [...sections, ...functionSections] };
}
