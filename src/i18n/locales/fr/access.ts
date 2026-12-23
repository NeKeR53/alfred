/** Libellés de la rubrique `access`, en français : la référence des autres langues (`../<langue>/access.ts`). */
export const access = {
  list: "Ce que chaque module peut toucher",
  none: "Aucun module ne touche à vos dossiers ni à vos comptes.",
  readsAndWrites: "lit et écrit",
  removed: (module: string, what: string) => `${module} ne touche plus à « ${what} »`,
  notRestored: "L’accès n’a pas été remis",
  notRevoked: "L’accès n’a pas été retiré",
  grantsTitle: "Accès accordés",
  grantsReadFailed: "Les accès accordés n’ont pas pu être lus",
  grantsLoading: "Chargement des accès…",
  foldersTitle: "Dossiers de l’ordinateur",
  foldersReadFailed: "Les dossiers n’ont pas pu être lus",
  noSpaceTitle: "Aucun espace de travail ouvert",
  noSpaceDescription: "Les accès appartiennent à un espace de travail : ouvrez-en un depuis l’accueil d’Alfred.",
};
