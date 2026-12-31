/**
 * Ce qu’un créateur a fait dans un module, lu sans appel : ses pages, ses fonctions et ses automatisations, tirées de
 * l’espace déjà connu (`snapshot`) et de la fiche des modules (`modules.overview`). Rien ici
 * ne dit un état en cours (exécution, tâche de fond) : la page Création montre une définition.
 */
import type { StatusTone } from "socle-ui";
import type { AlfredMessages } from "../../../../i18n";
import type { ModuleSummary, ResolvedFunction, Snapshot } from "../../../../lib/types";
import type { FunctionTests } from "../../../functions/api";
import type { ModuleOverview } from "../../../moduleStore/api";
import { cadence } from "../../../schedules/api";

type Messages = AlfredMessages["creation"];

/** Comparaison de deux versions `x.y.z` : positif si `a` est plus récente. */
function compareVersions(a: string, b: string): number {
  const parts = (version: string) => version.split(/[.-]/).map((part) => Number.parseInt(part, 10) || 0);
  const [left, right] = [parts(a), parts(b)];
  for (let index = 0; index < Math.max(left.length, right.length); index++) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) return difference;
  }
  return 0;
}

export type PublicationState = "notPublished" | "changed" | "upToDate";

/** État de publication d’un module : jamais publié, modifié depuis (fichiers ou version), ou à jour partout. */
export function publicationState(module: Pick<ModuleOverview, "version" | "publications">): PublicationState {
  if (module.publications.length === 0) return "notPublished";
  const changed = module.publications.some(
    (publication) => publication.modified || compareVersions(module.version, publication.version) > 0,
  );
  return changed ? "changed" : "upToDate";
}

export const PUBLICATION_TONES: Record<PublicationState, StatusTone> = {
  notPublished: "neutral",
  changed: "warning",
  upToDate: "success",
};

/** Un module fait ici : ni installé depuis un marketplace, ni importé. */
export const isOwn = (module: Pick<ModuleOverview, "origin">) => module.origin.kind !== "marketplace";

export interface PageFact {
  id: string;
  title: string;
  subtitle?: string;
}

/**
 * Les pages que le module apporte, une fois chacune : ses modèles de page. Sans modèles connus, ses pages du menu,
 * sans les copies par compte. Leur rangement (menu, onglets) est un réglage d’Alfred, pas de la création.
 */
export function pagesOf(snapshot: Snapshot | null | undefined, module: string): PageFact[] {
  const templates = (snapshot?.templates ?? []).filter((template) => template.module === module);
  if (templates.length > 0)
    return templates.map((template) => ({
      id: template.reference,
      title: template.title,
      ...(template.description ? { subtitle: template.description } : {}),
    }));
  const seen = new Map<string, PageFact>();
  for (const section of snapshot?.sections ?? []) {
    if (section.module !== module) continue;
    for (const page of section.pages) {
      const id = page.template ?? page.reference.split("@")[0] ?? page.reference;
      if (!seen.has(id))
        seen.set(id, { id, title: page.title, ...(page.description ? { subtitle: page.description } : {}) });
    }
  }
  return [...seen.values()];
}

export interface FunctionFact {
  id: string;
  name: string;
  purpose: string;
  access: string;
  check: string;
  tone: StatusTone;
  fn: ResolvedFunction;
  hasTests: boolean;
  [key: string]: unknown;
}

/** L’état de vérification d’une fonction, en mots simples : d’abord ce qui l’empêche de tourner, puis ses tests. */
function checkOf(
  t: Messages["functions"]["states"],
  fn: ResolvedFunction,
  tests: FunctionTests[] | undefined,
): { label: string; tone: StatusTone } {
  if (fn.missing) return { label: t.missing, tone: "warning" };
  if (fn.errors.length > 0)
    return { label: (fn.runtime ?? "ts") === "ts" ? t.broken : t.noInterpreter, tone: "danger" };
  if (fn.kept === "toValidate") return { label: t.toValidate, tone: "warning" };
  if (!(fn.tests ?? []).length) return { label: t.none, tone: "neutral" };
  if (!tests) return { label: t.reading, tone: "pending" };
  const state = tests.find((item) => item.function === fn.reference)?.state ?? "toVerify";
  if (state === "passed") return { label: t.passed, tone: "success" };
  if (state === "failed") return { label: t.failed, tone: "danger" };
  if (state === "partial") return { label: t.partial, tone: "pending" };
  if (state === "none") return { label: t.none, tone: "neutral" };
  return { label: t.toVerify, tone: "pending" };
}

/** Les fonctions du module, une ligne chacune : nom, à quoi elle sert, lecture ou écriture, vérification. */
export function functionsOf(
  t: Messages,
  functions: ResolvedFunction[] | undefined,
  module: string,
  tests: FunctionTests[] | undefined,
): FunctionFact[] {
  return (functions ?? [])
    .filter((fn) => fn.module === module)
    .map((fn) => {
      const check = checkOf(t.functions.states, fn, tests);
      return {
        id: fn.reference,
        name: fn.id,
        purpose: fn.description || t.functions.noDescription,
        access: t.functions.access[fn.effect === "read" ? "read" : fn.draft ? "draft" : "write"],
        check: check.label,
        tone: check.tone,
        fn,
        hasTests: (fn.tests ?? []).length > 0,
      };
    });
}

export interface AutomationFact {
  id: string;
  what: string;
  when: string;
  fn: string;
  [key: string]: unknown;
}

/** Ce que le module automatise, tel qu’il le déclare : ses planifications (leur rythme), puis ses webhooks. */
export function automationsOf(t: Messages, module: ModuleSummary): AutomationFact[] {
  return [
    ...module.schedules.map((schedule) => ({
      id: `schedule:${schedule.id}`,
      what: schedule.description || schedule.id,
      when: capitalized(
        cadence({
          everyMinutes: schedule.everyMinutes ?? null,
          everySeconds: schedule.everySeconds ?? null,
          at: schedule.at ?? null,
        }),
      ),
      fn: schedule.function,
    })),
    ...module.webhooks.map((webhook) => ({
      id: `webhook:${webhook.id}`,
      what: webhook.description || webhook.id,
      when: t.automations.webhook,
      fn: webhook.function,
    })),
  ];
}

const capitalized = (text: string) => text.replace(/^./, (first) => first.toUpperCase());
