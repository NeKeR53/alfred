/**
 * Crochet des outils React, posé avant `react-dom` (premier fichier de `setupFiles`) : React le prévient à chaque
 * validation. Sans abonné, il ne fait rien. Les budgets de rendu (tests/renderBudgets.test.tsx) s’y abonnent.
 */
type Root = { current: unknown };
type Listener = (root: Root) => void;

let listener: Listener | undefined;

/** Suit les validations React jusqu’à l’appel de la fonction renvoyée. */
export function onReactCommit(next: Listener) {
  listener = next;
  return () => {
    if (listener === next) listener = undefined;
  };
}

const renderers = new Map<number, unknown>();
const hook = {
  supportsFiber: true,
  renderers,
  inject(renderer: unknown) {
    renderers.set(renderers.size + 1, renderer);
    return renderers.size;
  },
  onCommitFiberRoot(_id: number, root: Root) {
    listener?.(root);
  },
  onCommitFiberUnmount() {},
  onPostCommitFiberRoot() {},
  onScheduleFiberRoot() {},
  checkDCE() {},
};
const host = globalThis as { __REACT_DEVTOOLS_GLOBAL_HOOK__?: unknown };
host.__REACT_DEVTOOLS_GLOBAL_HOOK__ ??= hook;
if (typeof window !== "undefined")
  (window as { __REACT_DEVTOOLS_GLOBAL_HOOK__?: unknown }).__REACT_DEVTOOLS_GLOBAL_HOOK__ ??= hook;
