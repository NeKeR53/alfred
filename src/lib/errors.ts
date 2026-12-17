/** Texte d’une erreur à montrer : le message d’une `Error`, sinon la valeur rejetée elle-même, en texte. */
export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
