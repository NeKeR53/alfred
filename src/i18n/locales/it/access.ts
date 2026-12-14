import type { access as reference } from "../fr/access";

/** Libellés de la rubrique `access` en italien. Mêmes clés et arguments que `../fr/access.ts`. */
export const access: typeof reference = {
  columns: { access: "Accesso", since: "Dal" },
  revokeTitle: (who: string, what: string) => `Revocare l’accesso di ${who} a ${what}?`,
  revokeMessage: "Al prossimo uso, Alfred ti chiederà di nuovo il consenso prima di permetterlo.",
  revokeConfirm: "Revoca",
  revoked: "Accesso revocato",
  notRevoked: "L’accesso non è stato revocato",
  revoke: "Revoca l’accesso",
  grantsTitle: "Accessi concessi",
  grantsDescription:
    "Quando una pagina o una funzione vuole usare un client o la funzione di un altro modulo, Alfred ti chiede il consenso una volta, poi se lo ricorda.",
  grantsReadFailed: "Non è stato possibile leggere gli accessi concessi",
  grantsLoading: "Caricamento degli accessi…",
  grantsEmptyTitle: "Nessun accesso concesso",
  grantsEmptyDescription: "Nessuna pagina ha ancora chiesto l’accesso a un client o a una funzione di un altro modulo.",
  foldersTitle: "Cartelle del computer",
  foldersDescription:
    "Cartelle del tuo computer che i moduli possono leggere, modificare e gestire con Git. Un accesso si revoca qui o nella scheda del modulo.",
  foldersReadFailed: "Non è stato possibile leggere le cartelle",
  foldersLoading: "Caricamento delle cartelle…",
  foldersEmpty: "Nessuna cartella del computer è concessa a un modulo.",
  folderDescription: (path: string, module: string, byAgent: boolean, date: string) =>
    `${path} · modulo ${module} · concessa${byAgent ? " dall’agente" : ""} il ${date}`,
  revokeFolder: (label: string) => `Revoca l’accesso a ${label}`,
  revokeFolderTitle: (label: string) => `Revocare l’accesso a «${label}»?`,
  revokeFolderMessage: (module: string, path: string) =>
    `${module} non potrà più leggere né modificare ${path}. I file restano sul tuo computer.`,
  noSpaceTitle: "Nessuno spazio di lavoro aperto",
  noSpaceDescription: "Gli accessi appartengono a uno spazio di lavoro: aprine uno dalla schermata iniziale di Alfred.",
};
