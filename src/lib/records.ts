/**
 * Copie de `record` sans la clé `key`. Hors des composants : React Compiler 1.0 refuse la déstructuration à clé
 * calculée (`const { [key]: _, ...rest } = record`) et laisse alors toute la fonction sans mémoïsation.
 */
export function withoutKey<T>(record: Record<string, T>, key: string): Record<string, T> {
  const { [key]: _removed, ...rest } = record;
  return rest;
}
