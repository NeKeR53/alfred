import type { navigationSettings as reference } from "../fr/navigationSettings";

/** Libellés de la rubrique `navigationSettings` en italien. Mêmes clés et arguments que `../fr/navigationSettings.ts`. */
const plural = (count: number, one: string, many: string) => (count === 1 ? one : many);

export const navigationSettings: typeof reference = {
  moduleDisabled: (name: string) => `Modulo ${name} disattivato`,
  hidden: "Nascosta",
  readOnly: "Sola lettura",
  openModule: (name: string) => `Apri la scheda del modulo ${name}`,
  show: (subject: string) => `Mostra di nuovo ${subject}`,
  hide: (subject: string) => `Nascondi ${subject}`,
  moveUp: (subject: string) => `Sposta in alto ${subject}`,
  moveDown: (subject: string) => `Sposta in basso ${subject}`,
  rename: (subject: string) => `Rinomina ${subject}`,
  history: (subject: string) => `Cronologia di ${subject}`,
  pageSubject: (title: string) => `la pagina ${title}`,
  sectionSubject: (label: string) => `la sezione ${label}`,
  renameSectionTitle: (label: string) => `Rinomina la sezione «${label}»`,
  renamePageTitle: (label: string) => `Rinomina la pagina «${label}»`,
  renameSubmit: "Rinomina",
  name: "Nome",
  tabCount: (count: number) => `${count} ${plural(count, "scheda", "schede")}`,
  sectionsTitle: "Sezioni del menu",
  sectionsDescription:
    "L’ordine e il nome delle sezioni del menu a sinistra. Le pagine si attivano dalla scheda del loro modulo (Moduli).",
  sectionsEmpty: "Nessuna sezione. Chiedi all’agente di creare una pagina.",
  tabsTitle: (label: string) => `Schede di «${label}»`,
  settingsPagesTitle: "Pagine delle Impostazioni",
  settingsPagesDescription: "Le pagine dello spazio di lavoro messe nelle Impostazioni, dopo le voci integrate.",
  settingsPagesEmpty: "Nessuna pagina.",
  pageHistory: {
    change: "Modifica",
    date: "Data",
    undoTitle: "Tornare alla versione prima di questo commit?",
    undoMessage: (message: string) =>
      `La pagina riprende il contenuto che aveva prima di «${message}». Quello che il suo file ha ricevuto da allora viene sostituito. Gli altri file non cambiano e non viene fatto alcun commit.`,
    undoConfirm: "Torna a questa versione",
    undoCancel: "Mantieni",
    undone: "Versione precedente ripristinata",
    latest: " · ultima",
    title: (title: string) => `Cronologia di «${title}»`,
    description: (file: string) => `${file} · commit del tuo repository git; Alfred non ne crea`,
    readFailed: "Non è stato possibile leggere la cronologia",
    emptyTitle: "Nessun commit per questa pagina",
    emptyDescription: "Le sue modifiche compaiono qui una volta committate nel repository git dello spazio.",
    tableLabel: (title: string) => `Modifiche di ${title}`,
    undo: "Torna alla versione precedente",
  },
};
