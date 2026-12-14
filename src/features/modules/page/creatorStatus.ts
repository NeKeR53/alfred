/**
 * Données du tableau de bord du créateur, en plus de `modules.overview` (déjà lu par la page) :
 * - `modules.creatorStatus` : fichiers changés depuis chaque publication, fichiers non enregistrés et commits non
 *   poussés de l’espace, pour tous les modules en une commande ;
 * - `functions.tests` sans module : l’état des tests de toutes les fonctions, en une commande ;
 * - `modules.check` : lancé à la demande, module par module ; son dernier résultat reste ici.
 *
 * Chemin de chargement : la grille s’affiche avec `modules.overview` ; ces deux lectures partent ensemble à
 * l’ouverture et à chaque relecture de la fiche des modules, et chacune remplit ses pastilles à son arrivée. Une
 * lecture en échec garde sa dernière valeur et dit son erreur ; deux lectures identiques en même temps n’en font qu’une.
 */
import { create } from "zustand";
import { messages } from "../../../i18n";
import { invoke } from "../../../lib/native";
import { notify } from "../../../shell/notifications";
import { type FunctionTests, functionTestsApi } from "../../functions/tests";
import { errorMessage } from "../api";

export interface CreatorModuleStatus {
  module: string;
  publications: Array<{ source: string; version: string; changedFiles: string[] | null }>;
  /** `null` : l’espace n’est pas un dépôt git lisible. `unpushed` est `null` sans dépôt distant suivi. */
  git: { uncommitted: number; unpushed: number | null } | null;
}

export interface CreatorStatus {
  modules: CreatorModuleStatus[];
  git: { repository: boolean; upstream: string | null; error: string | null } | null;
}

export interface CheckSummary {
  ok: boolean;
  problems: number;
  failedTests: number;
  checkedAt: string;
}

export type CheckState = { running: true } | ({ running: false } & CheckSummary) | { running: false; error: string };

interface CreatorState {
  status?: CreatorStatus;
  statusError?: string;
  tests?: FunctionTests[];
  testsError?: string;
  /** Une relecture demandée par « Actualiser » est en cours (la grille garde ses valeurs). */
  reading: boolean;
  checks: Record<string, CheckState>;
}

export const useCreatorStatus = create<CreatorState>(() => ({ reading: false, checks: {} }));

let pending: Promise<void> | null = null;

/**
 * Relit l’état git et les tests ; un appel pendant une lecture en cours la rejoint. `shown` : la relecture se voit
 * (« Actualiser ») ; une relecture de fond ne redessine la page qu’à l’arrivée des valeurs.
 */
export function readCreatorStatus(shown = false): Promise<void> {
  if (shown) useCreatorStatus.setState({ reading: true });
  if (pending) return pending;
  // Les deux lectures se posent ensemble, en une seule mise à jour : la grille des modules se redessine une fois.
  const status = invoke<CreatorStatus>("modules.creatorStatus").then(
    (value): Partial<CreatorState> => ({ status: value, statusError: undefined }),
    (failure: unknown): Partial<CreatorState> => ({ statusError: errorMessage(failure) }),
  );
  const tests = functionTestsApi.status().then(
    (value): Partial<CreatorState> => ({ tests: value, testsError: undefined }),
    (failure: unknown): Partial<CreatorState> => ({ testsError: errorMessage(failure) }),
  );
  pending = Promise.all([status, tests]).then(([git, read]) => {
    pending = null;
    // Une relecture qui ne change rien garde les valeurs d’avant : la grille ne se redessine pas pour rien.
    const current = useCreatorStatus.getState();
    const same = (key: "status" | "tests") => JSON.stringify(current[key]) === JSON.stringify({ ...git, ...read }[key]);
    useCreatorStatus.setState({
      ...git,
      ...read,
      ...(same("status") ? { status: current.status } : {}),
      ...(same("tests") ? { tests: current.tests } : {}),
      reading: false,
    });
  });
  return pending;
}

/** Remet l’état à zéro (changement d’espace, tests). */
export function resetCreatorStatus() {
  pending = null;
  useCreatorStatus.setState(useCreatorStatus.getInitialState(), true);
}

/** Lance `check` sur un module ; rend son résumé, ou l’erreur dans l’état du module. */
export async function runCheck(module: string): Promise<CheckState> {
  const set = (state: CheckState) =>
    useCreatorStatus.setState((current) => ({ checks: { ...current.checks, [module]: state } }));
  set({ running: true });
  let result: CheckState;
  try {
    const summary = await invoke<CheckSummary>("modules.check", { module });
    result = { running: false, ...summary };
  } catch (failure) {
    result = { running: false, error: errorMessage(failure) };
  }
  set(result);
  // check lance les tests de lecture : leur état a changé.
  void readCreatorStatus();
  return result;
}

/** Lance `check` sur un module et dit son résultat par une notification (carte du tableau de bord, panneau du module). */
export async function launchCheck(module: { module: string; name: string }): Promise<void> {
  const d = messages().modules.creator.dashboard;
  const result = await runCheck(module.module);
  if (result.running) return;
  if ("error" in result) notify({ title: d.checkFailed(module.name), description: result.error, tone: "error" });
  else
    notify({
      title: result.ok ? d.checkOk(module.name) : d.checkProblems(module.name),
      tone: result.ok ? "success" : "warning",
    });
}
