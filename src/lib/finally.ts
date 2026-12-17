/**
 * `try { return run(); } finally { last(); }`, hors des composants : React Compiler 1.0 refuse toute fonction qui écrit
 * un `finally` et la laisse alors sans mémoïsation. Le résultat ou l’erreur de `run` passe tel quel.
 */
export function withFinally<T>(run: () => T, last: () => void): T {
  try {
    return run();
  } finally {
    last();
  }
}
