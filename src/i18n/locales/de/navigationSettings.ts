import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en allemand. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Modul ${name} deaktiviert`,
  hidden: "Ausgeblendet",
  readOnly: "Schreibgeschützt",
  openModule: (name: string) => `Steckbrief des Moduls ${name} öffnen`,
  show: (subject: string) => `${subject} wieder einblenden`,
  hide: (subject: string) => `${subject} ausblenden`,
  moveUp: (subject: string) => `${subject} nach oben verschieben`,
  moveDown: (subject: string) => `${subject} nach unten verschieben`,
  rename: (subject: string) => `${subject} umbenennen`,
  history: (subject: string) => `Verlauf: ${subject}`,
  pageSubject: (title: string) => `Seite ${title}`,
  sectionSubject: (label: string) => `Abschnitt ${label}`,
  renameSectionTitle: (label: string) => `Abschnitt „${label}“ umbenennen`,
  renamePageTitle: (label: string) => `Seite „${label}“ umbenennen`,
  renameSubmit: "Umbenennen",
  name: "Name",
  tabCount: (count: number) => `${count} ${plural(count, "Tab", "Tabs")}`,
  sectionsTitle: "Menüabschnitte",
  sectionsDescription:
    "Reihenfolge und Namen der Abschnitte im linken Menü. Seiten werden im Steckbrief ihres Moduls aktiviert (Module).",
  sectionsEmpty: "Keine Abschnitte. Bitten Sie den Agenten, eine Seite zu erstellen.",
  tabsTitle: (label: string) => `Tabs von „${label}“`,
  settingsPagesTitle: "Seiten in den Einstellungen",
  settingsPagesDescription:
    "Seiten des Arbeitsbereichs, die in den Einstellungen nach den integrierten Rubriken stehen.",
  settingsPagesEmpty: "Keine Seiten.",
  pageHistory: {
    change: "Änderung",
    date: "Datum",
    undoTitle: "Zur Version vor diesem Commit zurückkehren?",
    undoMessage: (message: string) =>
      `Die Seite erhält wieder den Inhalt, den sie vor „${message}“ hatte. Was ihre Datei seitdem erhalten hat, wird ersetzt. Andere Dateien ändern sich nicht, und nichts wird committet.`,
    undoConfirm: "Zu dieser Version zurückkehren",
    undoCancel: "Behalten",
    undone: "Vorherige Version wiederhergestellt",
    latest: " · neueste",
    title: (title: string) => `Verlauf von „${title}“`,
    description: (file: string) => `${file} · Commits aus Ihrem Git-Repository; Alfred erstellt keine`,
    readFailed: "Der Verlauf konnte nicht gelesen werden",
    emptyTitle: "Keine Commits für diese Seite",
    emptyDescription:
      "Ihre Änderungen erscheinen hier, sobald sie im Git-Repository des Arbeitsbereichs committet sind.",
    tableLabel: (title: string) => `Änderungen an ${title}`,
    undo: "Zur vorherigen Version zurückkehren",
  },
};
