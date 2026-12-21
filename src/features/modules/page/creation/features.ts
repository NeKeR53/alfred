/**
 * Section « Fonctionnalités » de la page d’un module en création : toutes les fonctionnalités qu’Alfred offre à un
 * module, et celles que ce module utilise.
 *
 * Chemin de chargement :
 * - premier affichage : ce que l’espace connu (`snapshot`) dit déjà du module (comptes, planifications, webhooks,
 *   mémoire, tables partagées, skills, modules requis, agent imposé), sans attendre ;
 * - arrière-plan : `modules.features`, une commande par module, lit son `module.json` et son code (appels du SDK),
 *   hors du fil principal côté Rust ; deux lectures du même module en même temps n’en font qu’une ;
 * - panne : la dernière lecture reste affichée, l’erreur est dite, et les fonctionnalités non vues restent sans « + »
 *   (une erreur n’est jamais une absence).
 */
import { create } from "zustand";
import type { AlfredMessages } from "../../../../i18n";
import { errorMessage } from "../../../../lib/errors";
import { invoke } from "../../../../lib/native";
import type { ModuleSummary } from "../../../../lib/types";
import { setComposerDraft } from "../../../agent/drafts";
import { useAgents } from "../../../agent/store";
import { BUILDER_AGENT } from "../../../roster/store";
import catalog from "./features.json";

export type FeatureGroup = "data" | "knowledge" | "ai" | "links" | "automation";

/** Où se règle une fonctionnalité utilisée ; absent : rien à régler. */
export type FeatureSetting = "agent" | "module" | "activity" | "history" | "skills";

/** Une fonctionnalité nommée par le catalogue (`features.json`). */
export type FeatureId = string;

export interface Feature {
  id: FeatureId;
  group: FeatureGroup;
  setting?: FeatureSetting;
}

/**
 * Catalogue, dans l’ordre d’affichage : `features.json`, la seule source, que la détection du cœur
 * (`module_features.rs`) lit aussi. `tests/moduleFeatures.test.ts` vérifie qu’il couvre tout ce qu’Alfred offre aux
 * modules, et que chaque entrée a son libellé, son aide, sa demande et son icône. L’ordre ne bouge pas quand une
 * lecture arrive.
 */
export const FEATURES: readonly Feature[] = (catalog.features as Feature[]).map(({ id, group, setting }) =>
  setting ? { id, group, setting } : { id, group },
);

export const FEATURE_GROUPS: FeatureGroup[] = ["data", "knowledge", "ai", "links", "automation"];

export const FEATURE_SETTINGS: FeatureSetting[] = ["agent", "module", "activity", "history", "skills"];

/** Libellé, aide « ? » et demande du « + » d’une fonctionnalité, dans la langue choisie. */
export interface FeatureText {
  label: string;
  help: string;
  what: string;
}

export function featureText(t: AlfredMessages["creation"]["features"], id: FeatureId): FeatureText {
  return (t.items as Record<string, FeatureText>)[id] ?? { label: id, help: "", what: "" };
}

/** Ce qui montre qu’un module utilise une fonctionnalité : libellés de `module.json`, fichiers qui l’appellent. */
export interface FeatureEvidence {
  manifest: string[];
  files: string[];
}

export type FeatureMap = Partial<Record<FeatureId, FeatureEvidence>>;

/** Ce que l’espace connu dit déjà du module, sans lecture ; `skills` : ceux de la fiche des modules, s’il est lu. */
export function knownFeatures(module: ModuleSummary, skills: string[] = []): FeatureMap {
  const declared = (labels: string[]): FeatureEvidence | undefined =>
    labels.length ? { manifest: labels, files: [] } : undefined;
  const map: FeatureMap = {
    clients: declared(module.clients.map((client) => client.label || client.id)),
    schedules: declared(module.schedules.map((schedule) => schedule.description || schedule.id)),
    webhooks: declared(module.webhooks.map((webhook) => webhook.description || webhook.id)),
    memory: module.memory ? { manifest: [module.memory.help ?? ""], files: [] } : undefined,
    sync: declared(module.sync ?? []),
    skills: declared([...new Set([...skills, ...(module.skills ?? [])])]),
    requires: declared(module.requires.map((requirement) => requirement.module)),
  };
  return Object.fromEntries(Object.entries(map).filter(([, value]) => value)) as FeatureMap;
}

/** Les deux sources réunies : la lecture du module complète ce que l’espace sait déjà. */
export function mergeFeatures(known: FeatureMap, read: FeatureMap | undefined): FeatureMap {
  const merged: FeatureMap = { ...known };
  for (const [id, evidence] of Object.entries(read ?? {}) as Array<[FeatureId, FeatureEvidence]>) {
    const before = merged[id];
    merged[id] = before
      ? {
          manifest: before.manifest.length ? before.manifest : evidence.manifest,
          files: [...new Set([...before.files, ...evidence.files])],
        }
      : evidence;
  }
  return merged;
}

/** Une ligne courte sur la façon dont le module utilise une fonctionnalité. */
export function usageLine(t: AlfredMessages["creation"]["features"], evidence: FeatureEvidence): string {
  const labels = evidence.manifest.filter(Boolean);
  if (labels.length) return labels.slice(0, 3).join(", ") + (labels.length > 3 ? "…" : "");
  if (evidence.files.length) return t.inFiles(evidence.files.join(", "));
  return t.declared;
}

interface FeaturesRead {
  features?: Partial<Record<string, FeatureEvidence>>;
}

interface FeaturesState {
  read: Record<string, FeatureMap>;
  errors: Record<string, string>;
  load: (module: string) => Promise<void>;
}

const pending = new Map<string, Promise<void>>();

/** Oublie les lectures en cours et lues (tests, changement d’espace). */
export function resetModuleFeatures() {
  pending.clear();
  useModuleFeatures.setState({ read: {}, errors: {} });
}

/** Lecture partagée par module : la dernière valeur reste en cas d’échec, l’erreur est gardée à part. */
export const useModuleFeatures = create<FeaturesState>((set, get) => ({
  read: {},
  errors: {},
  load(module) {
    const running = pending.get(module);
    if (running) return running;
    const known = new Set<string>(FEATURES.map((feature) => feature.id));
    const run = invoke<FeaturesRead>("modules.features", { module })
      .then((result) => {
        const map = Object.fromEntries(
          Object.entries(result.features ?? {}).filter(([id, value]) => known.has(id) && value),
        ) as FeatureMap;
        const { [module]: _, ...errors } = get().errors;
        set({ read: { ...get().read, [module]: map }, errors });
      })
      .catch((error: unknown) => {
        set({ errors: { ...get().errors, [module]: errorMessage(error) } });
      })
      .finally(() => pending.delete(module));
    pending.set(module, run);
    return run;
  },
}));

/**
 * Ouvre une conversation de création neuve, comme Ctrl+N : avec Builder, qui construit.
 * Une conversation liée au module ne le pourrait pas (`agentModules.bind` : « Tu ne construis rien »). La demande
 * nomme le module et son dossier ; elle attend dans la saisie, l’utilisateur la relit et l’envoie.
 */
export async function askToBuild(text: string): Promise<void> {
  const agents = useAgents.getState();
  if (!agents.ready) await agents.load();
  // Construire est le métier de Builder (AP-35) : la conversation est la sienne. La page Création demande déjà le profil
  // créateur.
  const conversation = useAgents.getState().create({ agent: BUILDER_AGENT });
  setComposerDraft(conversation.id, { text });
  await useAgents.getState().show(conversation.id);
}
