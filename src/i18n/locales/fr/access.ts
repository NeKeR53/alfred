/** Libellés de la rubrique `access`, en français : la référence des autres langues (`../<langue>/access.ts`). */
export const access = {
  columns: { access: "Accès", since: "Depuis" },
  revokeTitle: (who: string, what: string) => `Retirer l’accès de ${who} à ${what} ?`,
  revokeMessage: "Au prochain usage, Alfred vous redemandera votre accord avant de laisser faire.",
  revokeConfirm: "Retirer",
  revoked: "Accès retiré",
  notRevoked: "L’accès n’a pas été retiré",
  revoke: "Retirer l’accès",
  grantsTitle: "Accès accordés",
  grantsDescription:
    "Quand une page ou une fonction veut utiliser un compte ou une fonction d’un autre module, Alfred vous demande votre accord une fois, puis s’en souvient.",
  grantsReadFailed: "Les accès accordés n’ont pas pu être lus",
  grantsLoading: "Chargement des accès…",
  grantsEmptyTitle: "Aucun accès accordé",
  grantsEmptyDescription: "Aucune page n’a encore demandé d’accès à un compte ou à une fonction d’un autre module.",
  foldersTitle: "Dossiers de l’ordinateur",
  foldersDescription:
    "Les dossiers de votre ordinateur que les modules peuvent lire et modifier. Un accès se retire ici ou dans la fiche du module.",
  foldersReadFailed: "Les dossiers n’ont pas pu être lus",
  foldersLoading: "Chargement des dossiers…",
  foldersEmpty: "Aucun dossier de l’ordinateur n’est accordé à un module.",
  folderDescription: (path: string, module: string, byAgent: boolean, date: string) =>
    `${path} · module ${module} · accordé${byAgent ? " par l’agent" : ""} le ${date}`,
  revokeFolder: (label: string) => `Retirer l’accès à ${label}`,
  revokeFolderTitle: (label: string) => `Retirer l’accès à « ${label} » ?`,
  revokeFolderMessage: (module: string, path: string) =>
    `${module} ne pourra plus lire ni modifier ${path}. Les fichiers restent sur votre ordinateur.`,
  noSpaceTitle: "Aucun espace de travail ouvert",
  noSpaceDescription: "Les accès appartiennent à un espace de travail : ouvrez-en un depuis l’accueil d’Alfred.",
};
