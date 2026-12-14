/**
 * Nom de la personne dans la zone du compte de la sidebar (layout-rules, `sidebar` → `account`) : c'est elle qui
 * utilise l'app, pas l'assistant. Alfred n'a pas de compte en ligne : le nom vient de la session du système, lue dans
 * le dossier personnel que donne `app.info` (`/Users/alexandre`, `C:\Users\alexandre`). Première lettre en
 * majuscule ; « Vous » si le dossier est inconnu.
 */
import { messages } from "../i18n";
import { intlLocale } from "../i18n/format";

export function accountName(home: string | null | undefined): string {
  const login = home
    ?.split(/[\\/]+/)
    .filter(Boolean)
    .pop()
    ?.trim();
  if (!login) return messages().shell.you;
  return login.charAt(0).toLocaleUpperCase(intlLocale()) + login.slice(1);
}
