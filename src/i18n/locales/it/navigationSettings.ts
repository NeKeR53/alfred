import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en italien. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Modulo ${name} disattivato`,
  openModule: (name: string) => `Apri la scheda del modulo ${name}`,
  tabsTitle: (label: string) => `Schede di «${label}»`,
  show: (name: string) => `Rimetti ${name} nel menu`,
  hide: (name: string) => `Nascondi ${name}`,
  nameOf: (name: string) => `Nome di ${name}`,
  iconOf: (name: string) => `Cambia l’icona di ${name}`,
  openTabs: (name: string) => `Mostra le schede di ${name}`,
  closeTabs: (name: string) => `Chiudi le schede di ${name}`,
  shownTitle: "Nel menu",
  hiddenTitle: "Nascoste",
  nothingHidden: "Niente è nascosto.",
  allHidden: "Tutte le tue pagine sono nascoste.",
  empty: "Il menu si riempie con i tuoi moduli",
  chooseModule: "Scegli un modulo",
  inSettings: "Nelle Impostazioni",
  pageHistory: {
    change: "Modifica",
    date: "Data",
    undoTitle: "Tornare alla versione prima di questa modifica?",
    undoMessage: (message: string) =>
      `La pagina riprende il contenuto che aveva prima di «${message}». Ciò che il suo file ha ricevuto da allora viene sostituito. Gli altri file non cambiano.`,
    undoConfirm: "Torna a questa versione",
    undoCancel: "Mantieni",
    undone: "Versione precedente ripristinata",
    latest: " · ultima",
    title: (title: string) => `Cronologia di «${title}»`,
    description: (file: string) => `${file} · versioni salvate nella cronologia dello spazio`,
    readFailed: "Non è stato possibile leggere la cronologia",
    emptyTitle: "Nessuna versione salvata per questa pagina",
    emptyDescription: "Le sue modifiche compaiono qui una volta salvate nella cronologia dello spazio.",
    tableLabel: (title: string) => `Modifiche di ${title}`,
    undo: "Torna alla versione precedente",
  },
};
