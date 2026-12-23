import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en allemand. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Modul ${name} deaktiviert`,
  openModule: (name: string) => `Steckbrief des Moduls ${name} öffnen`,
  tabsTitle: (label: string) => `Tabs von „${label}“`,
  show: (name: string) => `${name} wieder ins Menü aufnehmen`,
  hide: (name: string) => `${name} ausblenden`,
  nameOf: (name: string) => `Name von ${name}`,
  iconOf: (name: string) => `Symbol von ${name} ändern`,
  openTabs: (name: string) => `Tabs von ${name} zeigen`,
  closeTabs: (name: string) => `Tabs von ${name} einklappen`,
  shownTitle: "Im Menü",
  hiddenTitle: "Ausgeblendet",
  nothingHidden: "Nichts ist ausgeblendet.",
  allHidden: "Alle Ihre Seiten sind ausgeblendet.",
  empty: "Das Menü füllt sich mit Ihren Modulen",
  chooseModule: "Modul auswählen",
  inSettings: "In den Einstellungen",
  pageHistory: {
    change: "Änderung",
    date: "Datum",
    undoTitle: "Zur Version vor dieser Änderung zurückkehren?",
    undoMessage: (message: string) =>
      `Die Seite erhält den Inhalt zurück, den sie vor „${message}“ hatte. Was ihre Datei seitdem erhalten hat, wird ersetzt. Andere Dateien ändern sich nicht.`,
    undoConfirm: "Zu dieser Version zurückkehren",
    undoCancel: "Behalten",
    undone: "Vorherige Version wiederhergestellt",
    latest: " · neueste",
    title: (title: string) => `Verlauf von „${title}“`,
    description: (file: string) => `${file} · im Verlauf des Arbeitsbereichs gespeicherte Versionen`,
    readFailed: "Der Verlauf konnte nicht gelesen werden",
    emptyTitle: "Keine gespeicherte Version für diese Seite",
    emptyDescription: "Ihre Änderungen erscheinen hier, sobald sie im Verlauf des Arbeitsbereichs gespeichert sind.",
    tableLabel: (title: string) => `Änderungen an ${title}`,
    undo: "Zur vorherigen Version zurückkehren",
  },
};
