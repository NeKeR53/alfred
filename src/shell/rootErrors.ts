/**
 * Remontée des erreurs de rendu de la racine React. La console de WebView2 ne donne pas toujours la pile des
 * composants (« An error occurred in the <item> component », sans « at … ») : elle est écrite ici en entier, avec
 * l’erreur, pour savoir quel composant et quels parents sont en cause.
 */
import type { ErrorInfo, RootOptions } from "react-dom/client";

type Kind = "non rattrapée" | "rattrapée" | "récupérable";

/** Texte journalisé : genre, erreur, puis la pile des composants (vide si React n’en donne pas). */
export function describeRootError(kind: Kind, error: unknown, info: Pick<ErrorInfo, "componentStack">): string {
  const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
  const stack = info.componentStack?.trim();
  return `Erreur de rendu ${kind} : ${message}\nComposants :${stack ? `\n${stack}` : " (pile non fournie)"}`;
}

function report(kind: Kind) {
  return (error: unknown, info: ErrorInfo) => console.error(describeRootError(kind, error, info), error);
}

/** Options de `createRoot` : chaque erreur est journalisée avec sa pile de composants. */
export const rootErrorOptions: RootOptions = {
  onUncaughtError: report("non rattrapée"),
  onCaughtError: report("rattrapée"),
  onRecoverableError: report("récupérable"),
};
