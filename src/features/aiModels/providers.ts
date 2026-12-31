/** Hôte d’une adresse, pour les phrases. */
export function hostOf(address: string): string {
  try {
    return new URL(address).host;
  } catch {
    return address;
  }
}

/**
 * Fournisseurs d’API proposés, avec leur adresse compatible OpenAI (documentation de chacun, décembre 2026).
 * « Autre » : toute adresse compatible OpenAI (vLLM, Ollama, proxy de l’entreprise).
 */
export const PROVIDERS = [
  { id: "openai", label: "OpenAI", baseUrl: "https://api.openai.com/v1" },
  { id: "mistral", label: "Mistral", baseUrl: "https://api.mistral.ai/v1" },
  { id: "groq", label: "Groq", baseUrl: "https://api.groq.com/openai/v1" },
  { id: "openrouter", label: "OpenRouter", baseUrl: "https://openrouter.ai/api/v1" },
] as const;

/** Le fournisseur d’une adresse, d’après son hôte ; `other` sinon. */
export function providerOf(baseUrl: string): string {
  const host = hostOf(baseUrl);
  return PROVIDERS.find((provider) => hostOf(provider.baseUrl) === host)?.id ?? (baseUrl ? "other" : "openai");
}

/** Nom montré d’une adresse : le fournisseur connu, sinon son hôte. */
export function providerName(baseUrl: string): string {
  const id = providerOf(baseUrl);
  return PROVIDERS.find((provider) => provider.id === id)?.label ?? hostOf(baseUrl);
}
