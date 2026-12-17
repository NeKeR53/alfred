/**
 * Logique du parcours de configuration d’un module, sans écran : skills requis, comptes, autres réglages, pages, puis
 * le récapitulatif. Tout se lit dans l’état réel (skills de l’espace, menu, comptes, tests) : le parcours reprend
 * toujours à la première étape incomplète.
 */
import type { PageTemplate, ResolvedPage, ResolvedSection, SectionTemplate, Snapshot } from "../../lib/types";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import type { ClientInstanceItem, ClientItem, ClientsOverview } from "../clients/api";
import { templateOfPage, templateOfSection, userPagesOf } from "../modules/menuApi";
import type { ModuleCli } from "../modules/store";
import type { AiSetupStep, ModuleSetup, SetupStep, SkillSetupStep } from "./api";

/** Entrée des Réglages dans le menu : jamais une place où ranger une page. */
const SETTINGS_ENTRY = SETTINGS_SECTION;

/** Clé `module/besoin` d’un besoin (`jira`, ou `autre-module/jira` pour une dépendance). */
export const needKey = (module: string, need: string) => (need.includes("/") ? need : `${module}/${need}`);

/** Un compte de l’espace qui peut servir à un besoin. */
export interface AccountOption {
  /**
   * Ce qu’on enregistre sur l’onglet : `instance` pour un compte du service du besoin, `client/instance` pour celui
   * d’un autre service du même type ; vide pour le compte unique d’un service à une seule adresse.
   */
  value: string;
  client: ClientItem;
  instance: ClientInstanceItem;
  /** Le compte vient d’un service créé pour un autre module. */
  shared: boolean;
}

/** Où en est un compte, en une valeur : de quoi choisir le texte de sa carte et ce qu’un clic fait. */
export type AccountState = "ready" | "untested" | "failed" | "approve" | "secret" | "connect" | "invalid";

export function accountState(instance: ClientInstanceItem): AccountState {
  switch (instance.status) {
    case "ready":
      return instance.lastTest?.ok ? "ready" : instance.lastTest ? "failed" : "untested";
    case "toValidate":
      return "approve";
    case "missingSecret":
      return "secret";
    case "toConnect":
      return "connect";
    default:
      return "invalid";
  }
}

/**
 * Un besoin du module : les onglets de ses pages qui en ont besoin, et le compte qu’ils utilisent aujourd’hui. Sans
 * page encore, `tabs` est vide : le compte choisi ira aux pages ajoutées ensuite.
 */
export interface NeedPlan {
  /** `module/besoin`. */
  key: string;
  /** Module qui déclare le besoin, et besoin tel que l’écrivent les onglets (`jira`, `atlassian/jira`). */
  module: string;
  need: string;
  /** Nom du compte, tel que l’utilisateur le connaît : « Jira », « Prefect ». */
  label: string;
  optional: boolean;
  /** Onglets des pages du module qui ont besoin de ce compte. */
  tabs: ResolvedPage[];
  /** Un onglet montre un compte par onglet (Prefect) : sans compte choisi, il attend. */
  followed: boolean;
}

/** Modèle d’un onglet de la page. */
export function templateOfTab(snapshot: Snapshot, page: ResolvedPage): PageTemplate | undefined {
  return snapshot.templates?.find((template) => template.reference === templateOfPage(page));
}

/** Pages du menu qui viennent du module, dans l’ordre du menu. */
export function entriesOf(snapshot: Snapshot, module: string): ResolvedSection[] {
  return userPagesOf(snapshot, module);
}

/** Le besoin d’une étape « compte », avec les onglets des pages du module qui s’en servent. */
export function needPlan(snapshot: Snapshot, setup: ModuleSetup, step: SetupStep): NeedPlan {
  const tabs: ResolvedPage[] = [];
  let written: string | undefined;
  let followed = false;
  for (const page of entriesOf(snapshot, setup.module).flatMap((entry) => entry.pages)) {
    const template = templateOfTab(snapshot, page);
    const need = template?.needs.find((candidate) => needKey(template.module, candidate) === step.key);
    if (!template || !need) continue;
    tabs.push(page);
    written ??= need;
    followed ||= page.perInstance === need || template.perInstance === need;
  }
  return {
    key: step.key,
    module: step.module,
    need: written ?? (step.module === setup.module ? step.need : step.key),
    label: step.label,
    optional: step.optional,
    tabs,
    followed,
  };
}

/** Service qui répond au besoin aujourd’hui (le sien), s’il existe. */
export function ownClient(overview: ClientsOverview | undefined, key: string): ClientItem | undefined {
  const id = overview?.needs.find((candidate) => candidate.key === key)?.client;
  return id ? overview?.clients.find((client) => client.id === id) : undefined;
}

/**
 * Comptes de l’espace qui peuvent servir au besoin : ceux de son service d’abord, puis ceux des services du même
 * type, quel que soit le module qui les a créés (`compatibleClients`).
 */
export function optionsOf(snapshot: Snapshot, overview: ClientsOverview | undefined, key: string): AccountOption[] {
  const own = ownClient(overview, key);
  const ids = snapshot.compatibleClients?.[key] ?? (own ? [own.id] : []);
  const ordered = own && !ids.includes(own.id) ? [own.id, ...ids] : ids;
  return ordered.flatMap((id) => {
    const client = overview?.clients.find((candidate) => candidate.id === id);
    if (!client) return [];
    const mine = client.id === own?.id;
    return client.instances.map((instance) => ({
      value: mine ? (client.simple ? "" : instance.id) : `${client.id}/${instance.id}`,
      client,
      instance,
      shared: !mine,
    }));
  });
}

/**
 * Compte qu’utilise le besoin : celui choisi sur le premier onglet ; sinon celui choisi pendant le parcours
 * (`chosen`) ; sinon, quand aucun onglet n’attend un compte à lui, le compte par défaut de son service.
 */
export function currentOption(plan: NeedPlan, options: AccountOption[], chosen?: string): AccountOption | undefined {
  const fromTab = plan.tabs.map((tab) => tab.accounts?.[plan.need]).find(Boolean);
  if (fromTab) return options.find((option) => option.value === fromTab);
  if (chosen !== undefined) {
    const picked = options.find((option) => option.value === chosen);
    if (picked) return picked;
  }
  if (plan.followed && plan.tabs.length > 0) return undefined;
  return (
    options.find((option) => !option.shared && option.instance.default) ?? options.find((option) => !option.shared)
  );
}

/** Un besoin est réglé quand son compte est prêt et que son dernier test a réussi. */
export function needDone(plan: NeedPlan, options: AccountOption[], chosen?: string): boolean {
  const current = currentOption(plan, options, chosen);
  return current !== undefined && accountState(current.instance) === "ready";
}

/**
 * Onglets dont on change le compte quand on en choisit un : ceux qui n’en ont pas encore, et ceux qui ont le même que
 * le premier. Un onglet ajouté pour un autre compte garde le sien.
 */
export function primaryTabs(plan: NeedPlan): ResolvedPage[] {
  const first = plan.tabs.map((tab) => tab.accounts?.[plan.need]).find(Boolean);
  return plan.tabs.filter((tab) => {
    const value = tab.accounts?.[plan.need];
    return !value || value === first;
  });
}

/** Modèles de pages proposés par le module : une carte par section qui a au moins un modèle. */
export function sectionChoices(snapshot: Snapshot, module: string) {
  const templates = (snapshot.templates ?? []).filter((template) => template.module === module);
  return (snapshot.sectionTemplates ?? []).flatMap((section) => {
    const own = section.pages
      .map((reference) => templates.find((template) => template.reference === reference))
      .filter((template): template is PageTemplate => Boolean(template));
    return own.length > 0 ? [{ section, templates: own }] : [];
  });
}

/** Une carte de l’étape « Quelles pages voulez-vous ? » : une page du menu, ou une page à ajouter. */
export interface PageDraft {
  key: string;
  section: SectionTemplate;
  templates: PageTemplate[];
  /** Page du menu qu’elle représente ; absente pour une page à ajouter. */
  entry?: string;
  label: string;
  checked: boolean;
}

/**
 * Cartes de départ : les pages déjà au menu, cochées ; décochées, celles qui en sont masquées (dont celles que le
 * module propose hors du menu) et celles d’un modèle qui n’y est pas.
 */
export function initialDrafts(snapshot: Snapshot, module: string): PageDraft[] {
  const entries = entriesOf(snapshot, module);
  return sectionChoices(snapshot, module).flatMap(({ section, templates }): PageDraft[] => {
    const existing = entries.filter((entry) => templateOfSection(entry) === section.id);
    if (existing.length === 0) return [{ key: section.id, section, templates, label: section.label, checked: false }];
    return existing.map((entry) => ({
      key: entry.id,
      section,
      templates,
      entry: entry.id,
      label: entry.label,
      checked: !entry.hidden,
    }));
  });
}

/**
 * Ce que les cartes changent au menu : pages à retirer, à masquer, à afficher, à renommer et à ajouter. Une page que le
 * module propose hors du menu se masque au lieu de partir : elle reste ouvrable par Ctrl+K.
 */
export function draftChanges(drafts: PageDraft[], snapshot: Snapshot) {
  const remove: string[] = [];
  const hide: string[] = [];
  const show: string[] = [];
  const rename: Array<{ entry: string; label: string }> = [];
  const add: Array<{ section: string; label: string; tabs: Array<{ page: string }> }> = [];
  for (const draft of drafts) {
    const label = draft.label.trim();
    if (draft.entry) {
      const current = snapshot.sections.find((section) => section.id === draft.entry);
      if (!draft.checked) {
        if (current?.hidden) continue;
        (draft.section.hiddenByDefault ? hide : remove).push(draft.entry);
        continue;
      }
      if (current?.hidden) show.push(draft.entry);
      if (current && label && label !== current.label) rename.push({ entry: draft.entry, label });
    } else if (draft.checked) {
      add.push({
        section: draft.section.id,
        label: label || draft.section.label,
        tabs: draft.templates.map((template) => ({ page: template.reference })),
      });
    }
  }
  return { remove, hide, show, rename, add };
}

/** Emplacement « en haut du menu » : aucune page avant (jamais l’identifiant d’une page, qui contient « / »). */
export const TOP = "^";

/** Section visible juste avant `entry` dans le menu, ou `TOP` ; sans `entry` (page à ajouter), la dernière visible. */
export function placeOf(snapshot: Snapshot, entry?: string): string {
  const visible = snapshot.sections.filter((section) => !section.hidden && section.id !== SETTINGS_ENTRY);
  if (!entry) return visible.at(-1)?.id ?? TOP;
  const index = visible.findIndex((section) => section.id === entry);
  if (index < 0) return visible.at(-1)?.id ?? TOP;
  return index === 0 ? TOP : (visible[index - 1]?.id ?? TOP);
}

/** Pages du menu après lesquelles en placer une autre : les pages visibles, sauf elle-même. */
export function placeAnchors(snapshot: Snapshot, entry?: string): ResolvedSection[] {
  return snapshot.sections.filter(
    (section) => !section.hidden && section.id !== entry && section.id !== SETTINGS_ENTRY,
  );
}

/** Ordre du menu avec `moved` placée juste après `after` (`TOP` : en tête). */
export function placedOrder(order: string[], moved: string, after: string): string[] {
  const rest = order.filter((id) => id !== moved);
  const at = after === TOP ? 0 : rest.indexOf(after) + 1;
  return [...rest.slice(0, at), moved, ...rest.slice(at)];
}

/** Identifiant des étapes du parcours. */
export const SKILLS = "skills";
export const SETTINGS = "reglages";
export const PAGES = "pages";
export const DONE = "fin";
export const accountStep = (key: string) => `compte:${key}`;

/** Les étapes du parcours, dans l’ordre : chacune seulement si le module en a besoin. */
export interface FlowSteps {
  ids: string[];
  skills: SkillSetupStep[];
  needs: SetupStep[];
  models: AiSetupStep[];
  tools: ModuleCli[];
  pages: boolean;
}

/**
 * Skills requis, puis un compte par besoin (le module, puis ses dépendances), puis les autres réglages (modèle d’IA à
 * choisir, outil du poste), puis les pages, puis le récapitulatif. `tools` : outils en ligne de commande du module,
 * une fois lus (absents tant qu’ils ne le sont pas).
 */
export function flowSteps(setup: ModuleSetup, snapshot: Snapshot, tools: ModuleCli[] = []): FlowSteps {
  const skills = setup.skillSteps ?? [];
  const needs = setup.steps;
  // Un modèle d’IA a sa place s’il ne tourne pas, si le module recommande un modèle (l’utilisateur voit où partent ses
  // données et peut le remplacer), ou si l’utilisateur a déjà fait un choix pour ce module (il le retrouve). Couvert
  // par le service IA d’Alfred ou le modèle installé, sans recommandation : rien à demander.
  const models = (setup.aiSteps ?? []).filter(
    (step) => step.state !== "ready" || step.choice.mode !== "auto" || step.via === "recommended",
  );
  const pages = sectionChoices(snapshot, setup.module).length > 0;
  return {
    skills,
    needs,
    models,
    tools,
    pages,
    ids: [
      ...(skills.length > 0 ? [SKILLS] : []),
      ...needs.map((step) => accountStep(step.key)),
      ...(models.length > 0 || tools.length > 0 ? [SETTINGS] : []),
      ...(pages ? [PAGES] : []),
      DONE,
    ],
  };
}

/** Les autres réglages sont faits : modèles non facultatifs prêts, outils trouvés dans la bonne version. */
export function settingsDone(flow: Pick<FlowSteps, "models" | "tools">): boolean {
  return (
    flow.models.every((step) => step.optional || step.state === "ready") &&
    flow.tools.every((tool) => tool.state === "ok")
  );
}

/**
 * Étape de la reprise : la première qui n’est pas faite (skill manquant, compte non facultatif pas prêt, réglage à
 * faire), sinon le récapitulatif. Les pages, déjà au menu après l’installation, ne retiennent pas la reprise. `need` :
 * l’étape d’un compte précis (celui qui manque à une page).
 */
export function resumeStep(
  flow: FlowSteps,
  setup: ModuleSetup,
  snapshot: Snapshot,
  overview: ClientsOverview | undefined,
  chosen: Record<string, string> = {},
  need?: string,
): string {
  if (need && flow.needs.some((step) => step.key === need)) return accountStep(need);
  if (flow.skills.some((step) => step.state !== "ready")) return SKILLS;
  const open = flow.needs.find(
    (step) =>
      !step.optional &&
      !needDone(needPlan(snapshot, setup, step), optionsOf(snapshot, overview, step.key), chosen[step.key]),
  );
  if (open) return accountStep(open.key);
  if (!settingsDone(flow)) return SETTINGS;
  return DONE;
}
