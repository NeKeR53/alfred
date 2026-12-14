/** Libellés de la rubrique `navigationSettings`, en français : la référence des autres langues (`../<langue>/navigationSettings.ts`). */
const plural = (count: number, one: string, many: string) => (count > 1 ? many : one);

export const navigationSettings = {
  moduleDisabled: (name: string) => `Module ${name} désactivé`,
  hidden: "Masquée",
  readOnly: "Lecture seule",
  openModule: (name: string) => `Ouvrir la fiche du module ${name}`,
  show: (subject: string) => `Réafficher ${subject}`,
  hide: (subject: string) => `Masquer ${subject}`,
  moveUp: (subject: string) => `Monter ${subject}`,
  moveDown: (subject: string) => `Descendre ${subject}`,
  rename: (subject: string) => `Renommer ${subject}`,
  history: (subject: string) => `Historique de ${subject}`,
  pageSubject: (title: string) => `la page ${title}`,
  sectionSubject: (label: string) => `la section ${label}`,
  renameSectionTitle: (label: string) => `Renommer la section « ${label} »`,
  renamePageTitle: (label: string) => `Renommer la page « ${label} »`,
  renameSubmit: "Renommer",
  name: "Nom",
  tabCount: (count: number) => `${count} ${plural(count, "onglet", "onglets")}`,
  sectionsTitle: "Sections du menu",
  sectionsDescription:
    "L’ordre et le nom des sections du menu de gauche. Les pages s’activent depuis la fiche de leur module (rubrique Modules).",
  sectionsEmpty: "Aucune section. Demandez à l’agent de créer une page.",
  tabsTitle: (label: string) => `Onglets de « ${label} »`,
  settingsPagesTitle: "Pages des Réglages",
  settingsPagesDescription:
    "Les pages de l’espace de travail placées dans les Réglages, après les rubriques intégrées.",
  settingsPagesEmpty: "Aucune page.",
  pageHistory: {
    change: "Modification",
    date: "Date",
    undoTitle: "Revenir à la version d’avant cette modification ?",
    undoMessage: (message: string) =>
      `La page reprend le contenu qu’elle avait avant « ${message} ». Ce que son fichier a reçu depuis est remplacé. Les autres fichiers ne changent pas.`,
    undoConfirm: "Revenir à cette version",
    undoCancel: "Garder",
    undone: "Version d’avant remise",
    latest: " · dernière",
    title: (title: string) => `Historique de « ${title} »`,
    description: (file: string) => `${file} · versions enregistrées dans l’historique de l’espace`,
    readFailed: "L’historique n’a pas pu être lu",
    emptyTitle: "Aucune version enregistrée pour cette page",
    emptyDescription: "Ses modifications apparaissent ici une fois enregistrées dans l’historique de l’espace.",
    tableLabel: (title: string) => `Modifications de ${title}`,
    undo: "Revenir à la version d’avant",
  },
};
