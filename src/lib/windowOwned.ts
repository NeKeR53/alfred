/**
 * Identifiants tenus par cette fenêtre, gardés dans `sessionStorage` : il survit au rechargement de la même fenêtre,
 * sans être partagé avec une autre. Un rechargement perd les objets qui suivaient ce travail, pas leur trace : la
 * page rechargée sait ce qu’elle doit clore.
 */
export function windowOwned(key: string) {
  const read = (): string[] => {
    try {
      const value: unknown = JSON.parse(sessionStorage.getItem(key) ?? "[]");
      return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];
    } catch (error) {
      console.warn(`Suivi du rechargement illisible (${key}) :`, error);
      return [];
    }
  };
  const write = (ids: string[]) => {
    try {
      if (ids.length) sessionStorage.setItem(key, JSON.stringify(ids));
      else sessionStorage.removeItem(key);
    } catch (error) {
      // Sans stockage, un rechargement ne sait pas ce que la page tenait : l’échéance du cœur y met fin.
      console.warn(`Suivi du rechargement non gardé (${key}) :`, error);
    }
  };
  return {
    read,
    own: (id: string) => write([...read().filter((item) => item !== id), id]),
    disown: (...ids: string[]) => write(read().filter((item) => !ids.includes(item))),
  };
}
