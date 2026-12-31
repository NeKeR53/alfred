/**
 * Stockage de la vue web. Une panne remonte à l’appelant, qui dit ce qu’il fait alors.
 */

const store = (area: () => Storage) => ({
  read: (key: string): string | null => area().getItem(key),
  write: (key: string, value: string) => area().setItem(key, value),
  remove: (key: string) => area().removeItem(key),
});

/** Gardé d’un lancement à l’autre, partagé entre les fenêtres. */
export const localStore = store(() => localStorage);

/** Gardé par cette fenêtre, rechargements compris. */
export const sessionStore = store(() => sessionStorage);
