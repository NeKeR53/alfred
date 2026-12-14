/** Tests des fonctions : état gardé par Alfred et lancement d’un test (voir `function_tests.rs`). */
import { useCallback, useEffect, useState } from "react";
import { messages } from "../../i18n";
import { invoke, onNativeEvent } from "../../lib/native";
import type { FunctionEffect } from "../../lib/types";
import { onCoreCatchUp } from "../../shell/coreLag";

export type TestStatus = "passed" | "failed" | "skipped";

export interface TestResult {
  status: TestStatus;
  message: string;
  /** Sortie reçue, en JSON mis en forme (coupée au-delà de quelques milliers de caractères). */
  output: string;
  testedAt?: string;
  durationMs?: number;
}

export interface TestItem {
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
    invoke<{ functions: FunctionTests[] }>("functions.tests", module ? { module } : {}).then(
      (result) => result.functions,
    ),
  run: (fn: string, test: string, options: { approved?: boolean; target?: string } = {}) =>
    invoke<TestResult & { function: string; test: string }>("functions.runTest", {
      function: fn,
      test,
      ...options,
    }),
};

/** État des tests des fonctions d’un module, relu à chaque test lancé et à chaque changement de l’espace. */
export function useFunctionTests(module: string) {
  const [tests, setTests] = useState<FunctionTests[]>();
  const load = useCallback(async () => {
    if (!module) return;
    try {
      setTests(await functionTestsApi.status(module));
    } catch {
      setTests([]);
    }
  }, [module]);
  useEffect(() => {
    if (!module) return;
    void load();
    const offTested = onNativeEvent("functions:tested", () => void load());
    const offSpace = onNativeEvent("space:changed", () => void load());
    const offCatchUp = onCoreCatchUp(load);
    return () => {
      offTested();
      offSpace();
      offCatchUp();
    };
  }, [load, module]);
  return { tests, reload: load };
}

type TestStateTone = "neutral" | "pending" | "success" | "warning" | "danger";

/** État avec son libellé dans la langue en cours. */
const testState = (id: FunctionTestState, tone: TestStateTone) => ({
  tone,
  get label() {
    return messages().functions.testStates[id];
  },
});

export const TEST_STATE_LABELS: Record<FunctionTestState, { readonly label: string; tone: TestStateTone }> = {
  none: testState("none", "neutral"),
  toVerify: testState("toVerify", "pending"),
  failed: testState("failed", "danger"),
  partial: testState("partial", "pending"),
  passed: testState("passed", "success"),
};
