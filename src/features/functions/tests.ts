/** Tests des fonctions : état gardé par Alfred et lancement d’un test (voir `function_tests.rs`). */

import type { FunctionEffect } from "../../lib/types";
import { core } from "./core";

type TestStatus = "passed" | "failed" | "skipped";

export interface TestResult {
  status: TestStatus;
  message: string;
  /** Sortie reçue, en JSON mis en forme (coupée au-delà de quelques milliers de caractères). */
  output: string;
  testedAt?: string;
  durationMs?: number;
}

interface TestItem {
  name: string;
  target: { field: string; label: string; hint?: string } | null;
  /** Dernier résultat, s’il vaut pour la fonction telle qu’elle est ; `null` : à vérifier. */
  result: TestResult | null;
}

/** `none` : aucun test ; `partial` : lectures réussies, écritures pas encore lancées. */
export type FunctionTestState = "none" | "toVerify" | "failed" | "partial" | "passed";

export interface FunctionTests {
  function: string;
  effect: FunctionEffect | null;
  state: FunctionTestState;
  passed: number;
  failed: number;
  pending: number;
  tests: TestItem[];
}

export const functionTestsApi = {
  status: (module?: string) =>
    core.functionsTests<{ functions: FunctionTests[] }>(module ? { module } : {}).then((result) => result.functions),
  run: (fn: string, test: string, options: { approved?: boolean; target?: string } = {}) =>
    core.functionsRunTest<TestResult & { function: string; test: string }>({
      function: fn,
      test,
      ...options,
    }),
};
